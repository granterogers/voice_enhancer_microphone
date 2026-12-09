//! One WASAPI shared-mode, event-driven stream (capture or render).

use crate::format::{DeviceFormat, SampleKind};
use resona_engine::StreamFormat;
use windows::core::Interface;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::CreateEventW;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Capture,
    Render,
}

pub struct Stream {
    client: IAudioClient,
    capture: Option<IAudioCaptureClient>,
    render: Option<IAudioRenderClient>,
    event: HANDLE,
    fmt: DeviceFormat,
    buffer_frames: u32,
    period_frames: u32,
    low_latency: bool,
    running: bool,
}

// SAFETY: every thread that touches a Stream has joined the MTA (see `ComGuard`), where WASAPI
// interfaces are free-threaded; the event HANDLE is a kernel object usable from any thread. A
// Stream is only ever used by one thread at a time (moved through the swap rings).
unsafe impl Send for Stream {}

const STANDARD_PERIOD_HNS: i64 = 100_000; // 10 ms

/// Read a (possibly extensible) WAVEFORMATEX into our format description.
unsafe fn parse_format(p: *const WAVEFORMATEX) -> Option<DeviceFormat> {
    let wf: WAVEFORMATEX = std::ptr::read_unaligned(p);
    let tag = wf.wFormatTag as u32;
    let (float, valid) = if tag == WAVE_FORMAT_EXTENSIBLE && wf.cbSize >= 22 {
        let ext: WAVEFORMATEXTENSIBLE = std::ptr::read_unaligned(p as *const WAVEFORMATEXTENSIBLE);
        let samples = ext.Samples;
        let sub = ext.SubFormat;
        (
            sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            samples.wValidBitsPerSample,
        )
    } else {
        (tag == WAVE_FORMAT_IEEE_FLOAT, wf.wBitsPerSample)
    };
    DeviceFormat::classify(
        wf.nSamplesPerSec,
        wf.nChannels,
        wf.wBitsPerSample,
        valid,
        float,
    )
}

/// A float32 extensible format at the given rate/channels (used with AUTOCONVERTPCM when the
/// device's own mix format is something we don't decode).
fn float_format(rate: u32, channels: u16) -> WAVEFORMATEXTENSIBLE {
    let block = 4 * channels;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * block as u32,
            nBlockAlign: block,
            wBitsPerSample: 32,
            cbSize: 22,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: if channels == 1 { 0x4 } else { 0x3 },
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

impl Stream {
    /// Open in shared, event-driven mode: IAudioClient3 at the engine's minimum period when the
    /// driver supports it, otherwise the standard 10 ms period.
    pub fn open(dev: &IMMDevice, flow: Flow) -> anyhow::Result<Self> {
        unsafe {
            let probe: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let mix = probe.GetMixFormat()?;
            let parsed = parse_format(mix);
            let (rate, channels) = {
                let wf: WAVEFORMATEX = std::ptr::read_unaligned(mix);
                (wf.nSamplesPerSec, wf.nChannels)
            };
            drop(probe);
            let result = match parsed {
                Some(fmt) => Self::init(dev, flow, mix, fmt, 0),
                None => {
                    // Unusual mix format: let the audio engine convert to float for us.
                    let f = float_format(rate, channels);
                    let fmt = DeviceFormat {
                        rate,
                        channels,
                        kind: SampleKind::F32,
                    };
                    Self::init(
                        dev,
                        flow,
                        &f as *const _ as *const WAVEFORMATEX,
                        fmt,
                        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    )
                }
            };
            CoTaskMemFree(Some(mix as *const _));
            result
        }
    }

    /// Open with a fixed float format, letting the Windows audio engine convert rate and channel
    /// count (used by the monitor/playback player, where quality-critical latency doesn't apply).
    pub fn open_converted(
        dev: &IMMDevice,
        flow: Flow,
        rate: u32,
        channels: u16,
    ) -> anyhow::Result<Self> {
        let f = float_format(rate, channels);
        let fmt = DeviceFormat {
            rate,
            channels,
            kind: SampleKind::F32,
        };
        unsafe {
            Self::init(
                dev,
                flow,
                &f as *const _ as *const WAVEFORMATEX,
                fmt,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            )
        }
    }

    unsafe fn init(
        dev: &IMMDevice,
        flow: Flow,
        wf: *const WAVEFORMATEX,
        fmt: DeviceFormat,
        extra_flags: u32,
    ) -> anyhow::Result<Self> {
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | extra_flags;
        // 1) Low-latency shared stream (Windows 10+, needs driver support).
        let mut low_latency = false;
        let mut period_frames = 0u32;
        let mut client: Option<IAudioClient> = None;
        if extra_flags == 0 {
            if let Ok(c3) = dev.Activate::<IAudioClient3>(CLSCTX_ALL, None) {
                let (mut def, mut fund, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
                if c3
                    .GetSharedModeEnginePeriod(wf, &mut def, &mut fund, &mut min, &mut max)
                    .is_ok()
                    && min > 0
                    && min < def
                    && c3.InitializeSharedAudioStream(flags, min, wf, None).is_ok()
                {
                    low_latency = true;
                    period_frames = min;
                    client = Some(c3.cast()?);
                }
            }
        }
        // 2) Standard 10 ms shared stream.
        let client = match client {
            Some(c) => c,
            None => {
                let c: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                c.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    STANDARD_PERIOD_HNS,
                    0,
                    wf,
                    None,
                )?;
                period_frames = (fmt.rate as i64 * STANDARD_PERIOD_HNS / 10_000_000) as u32;
                c
            }
        };
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let buffer_frames = client.GetBufferSize()?;
        let (capture, render) = match flow {
            Flow::Capture => (Some(client.GetService::<IAudioCaptureClient>()?), None),
            Flow::Render => (None, Some(client.GetService::<IAudioRenderClient>()?)),
        };
        log::info!(
            "{flow:?} stream: {} Hz × {} ch {:?}, period {} frames ({}), buffer {} frames",
            fmt.rate,
            fmt.channels,
            fmt.kind,
            period_frames,
            if low_latency {
                "IAudioClient3"
            } else {
                "standard"
            },
            buffer_frames
        );
        Ok(Self {
            client,
            capture,
            render,
            event,
            fmt,
            buffer_frames,
            period_frames,
            low_latency,
            running: false,
        })
    }

    pub fn stream_format(&self) -> StreamFormat {
        StreamFormat {
            rate: self.fmt.rate,
            channels: self.fmt.channels,
        }
    }
    pub fn event(&self) -> HANDLE {
        self.event
    }
    pub fn low_latency(&self) -> bool {
        self.low_latency
    }
    pub fn period_ms(&self) -> f32 {
        self.period_frames as f32 / self.fmt.rate as f32 * 1e3
    }
    /// Interleaved samples in a full device buffer (size scratch buffers with this).
    pub fn max_samples(&self) -> usize {
        self.buffer_frames as usize * self.fmt.channels as usize
    }

    pub fn start(&mut self) -> anyhow::Result<()> {
        if !self.running {
            unsafe { self.client.Start()? };
            self.running = true;
        }
        Ok(())
    }
    pub fn stop(&mut self) -> anyhow::Result<()> {
        if self.running {
            unsafe { self.client.Stop()? };
            self.running = false;
        }
        Ok(())
    }

    /// Fill the render buffer with silence before starting (avoids a startup glitch).
    pub fn prefill_silence(&mut self) -> windows::core::Result<()> {
        let Some(r) = &self.render else { return Ok(()) };
        unsafe {
            let pad = self.client.GetCurrentPadding()?;
            let n = self.buffer_frames.saturating_sub(pad);
            if n > 0 {
                r.GetBuffer(n)?;
                r.ReleaseBuffer(n, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            }
        }
        Ok(())
    }

    /// Drain every pending capture packet into `f` as interleaved f32. Real-time safe.
    #[inline]
    pub fn drain_capture(
        &mut self,
        scratch: &mut [f32],
        mut f: impl FnMut(&[f32]),
    ) -> windows::core::Result<()> {
        let Some(c) = &self.capture else {
            return Ok(());
        };
        let ch = self.fmt.channels as usize;
        let align = self.fmt.block_align();
        unsafe {
            loop {
                if c.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                c.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let mut done = 0usize;
                let total = frames as usize;
                let max_frames = (scratch.len() / ch).max(1);
                while done < total {
                    let n = (total - done).min(max_frames);
                    let out = &mut scratch[..n * ch];
                    if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                        out.fill(0.0);
                    } else {
                        let bytes = std::slice::from_raw_parts(data.add(done * align), n * align);
                        self.fmt.to_f32(bytes, out);
                    }
                    f(out);
                    done += n;
                }
                c.ReleaseBuffer(frames)?;
            }
        }
    }

    /// Top up the render buffer from `f` (interleaved f32). Real-time safe.
    #[inline]
    pub fn fill_render(
        &mut self,
        scratch: &mut [f32],
        mut f: impl FnMut(&mut [f32]),
    ) -> windows::core::Result<()> {
        let Some(r) = &self.render else { return Ok(()) };
        let ch = self.fmt.channels as usize;
        let align = self.fmt.block_align();
        unsafe {
            let pad = self.client.GetCurrentPadding()?;
            let avail = (self.buffer_frames.saturating_sub(pad) as usize).min(scratch.len() / ch);
            if avail == 0 {
                return Ok(());
            }
            let ptr = r.GetBuffer(avail as u32)?;
            let tmp = &mut scratch[..avail * ch];
            f(tmp);
            let bytes = std::slice::from_raw_parts_mut(ptr, avail * align);
            self.fmt.from_f32(tmp, bytes);
            r.ReleaseBuffer(avail as u32, 0)?;
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.stop();
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}
