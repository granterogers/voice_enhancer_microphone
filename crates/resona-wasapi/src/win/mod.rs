//! WASAPI implementation (Windows only).
//!
//! Threads:
//! * **audio thread** — the caller of [`WasapiBackend::run`]: MMCSS "Pro Audio", EcoQoS opt-out,
//!   waits on the capture/render events and drives the [`StreamAdapter`]. It never allocates,
//!   locks or logs; new streams arrive pre-built through a lock-free ring and old ones leave
//!   through another, so COM objects are released elsewhere.
//! * **control thread** — device-change notifications, stream (re)building, the "Live in"
//!   session watcher and idle detection.

mod cable;
mod com;
mod devices;
mod notify;
mod player;
mod policy;
mod sessions;
mod stream;
mod thread;

pub use cable::{
    cable_report, cable_state, restore_vb_cable, tidy_vb_cable, CableState, TidyOutcome,
};
pub use devices::{capture_endpoints, render_endpoints, vb_cable_render};
pub use player::run_player;
pub use policy::{
    default_capture_id, default_render_id, device_peaks, device_volume, set_default_device,
    set_device_mute, set_device_volume,
};
pub use sessions::live_sessions;

use crate::idle::IdleTracker;
use crate::{LiveSession, WasapiConfig};
use resona_engine::{AudioBackend, BlockProcessor, RunStats, StreamAdapter, StreamFormat};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stream::{Flow, Stream};
use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

/// State shared with the UI (read from any thread; written by the backend's threads).
#[derive(Default)]
pub struct BackendShared {
    /// Apps currently reading the virtual mic (control thread writes, UI reads).
    pub live_in: Mutex<Vec<LiveSession>>,
    pub idle: AtomicBool,
    pub capture_name: Mutex<String>,
    pub render_name: Mutex<String>,
    pub vb_cable_missing: AtomicBool,
    pub device_changes: AtomicU32,
    pub underruns: AtomicU64,
    pub overruns: AtomicU64,
    /// Capture + render device period, ms ×1000 (for the latency readout).
    pub device_latency_us: AtomicU32,
    /// Adapter buffering (ring target + resampler look-ahead), ms ×1000.
    pub buffer_latency_us: AtomicU32,
    /// "Low-latency (IAudioClient3)" vs "standard 10 ms" for each side.
    pub capture_low_latency: AtomicBool,
    pub render_low_latency: AtomicBool,
    /// Format of the open capture stream (control thread only), for adapters it builds.
    capture_format: Mutex<Option<StreamFormat>>,
}

/// Messages from the control thread to the audio thread (pre-built off the audio thread).
enum ToAudio {
    /// New capture stream + an input converter for its rate (None = 48 kHz).
    Capture(Box<Stream>, Option<resona_dsp::resample::Sinc>),
    /// New render stream with a fresh adapter for its format.
    Render(Box<Stream>, Box<StreamAdapter>),
}

/// Things the audio thread hands back to be dropped (COM Release, frees) off the audio thread.
enum Garbage {
    Stream(#[allow(dead_code)] Box<Stream>),
    Conv(#[allow(dead_code)] Option<resona_dsp::resample::Sinc>),
    Adapter(#[allow(dead_code)] Box<StreamAdapter>),
}

pub struct WasapiBackend {
    cfg: WasapiConfig,
    shared: Arc<BackendShared>,
    on_idle: Option<Box<dyn Fn(bool) + Send>>,
}

impl WasapiBackend {
    pub fn new(cfg: WasapiConfig) -> Self {
        Self {
            cfg,
            shared: Arc::new(BackendShared::default()),
            on_idle: None,
        }
    }
    pub fn shared(&self) -> Arc<BackendShared> {
        self.shared.clone()
    }
    /// Called from the control thread when the idle state changes (no app reading for 60 s).
    pub fn on_idle(&mut self, f: impl Fn(bool) + Send + 'static) {
        self.on_idle = Some(Box::new(f));
    }
}

const TARGET_FILL_MS: f32 = 10.0;

impl AudioBackend for WasapiBackend {
    fn name(&self) -> &str {
        "wasapi"
    }

    fn run(
        &mut self,
        proc: &mut dyn BlockProcessor,
        stop: &AtomicBool,
    ) -> anyhow::Result<RunStats> {
        let _com = com::ComGuard::mta()?;
        let _mmcss = thread::ProAudio::enter();
        proc.prepare_thread();
        let fill_ms = self.cfg.target_fill_ms.unwrap_or(TARGET_FILL_MS);

        // Initial streams (allocation is fine here: audio hasn't started yet).
        // Without VB-CABLE the mic still runs (meters, calibration, "Hear yourself"); the control
        // thread adds the render stream as soon as the cable is installed.
        let mut render = match open_render(&self.cfg)? {
            Some((r, name)) => {
                *self.shared.render_name.lock().unwrap() = name;
                Some(r)
            }
            None => {
                log::warn!("VB-CABLE not installed; running the mic without an output");
                self.shared.vb_cable_missing.store(true, Ordering::Relaxed);
                None
            }
        };
        let (mut capture, capture_name) = open_capture(&self.cfg)?;
        *self.shared.capture_name.lock().unwrap() = capture_name;
        *self.shared.capture_format.lock().unwrap() = Some(capture.stream_format());
        let mut adapter = Box::new(StreamAdapter::new(
            capture.stream_format(),
            render
                .as_ref()
                .map(|r| r.stream_format())
                .unwrap_or(StreamFormat::ENGINE),
            fill_ms,
        ));
        publish_latency(&self.shared, Some(&capture), render.as_deref(), &adapter);
        let mut cap_scratch = vec![0.0f32; capture.max_samples()];
        let mut ren_scratch =
            vec![0.0f32; render.as_ref().map_or(0, |r| r.max_samples()).max(1 << 16)];
        cap_scratch.resize(cap_scratch.len().max(1 << 16), 0.0);

        // Control thread: notifications, rebuilds, sessions.
        let (mut to_audio_tx, mut to_audio_rx) = rtrb::RingBuffer::<ToAudio>::new(4);
        let (mut garbage_tx, mut garbage_rx) = rtrb::RingBuffer::<Garbage>::new(16);
        let wake = unsafe { CreateEventW(None, false, false, None)? };
        let ctl_stop = Arc::new(AtomicBool::new(false));
        let need_capture = Arc::new(AtomicBool::new(false));
        let ctl = {
            let cfg = self.cfg.clone();
            let shared = self.shared.clone();
            let ctl_stop = ctl_stop.clone();
            let need_capture = need_capture.clone();
            let on_idle = self.on_idle.take();
            let wake = SendHandle(wake);
            std::thread::Builder::new()
                .name("resona-ctl".into())
                .spawn(move || {
                    control_loop(
                        cfg,
                        shared,
                        ctl_stop,
                        need_capture,
                        &mut to_audio_tx,
                        &mut garbage_rx,
                        wake,
                        on_idle,
                        fill_ms,
                    )
                })?
        };

        if let Some(r) = render.as_mut() {
            r.prefill_silence()?;
            r.start()?;
        }
        capture.start()?;
        let mut capture: Option<Box<Stream>> = Some(capture);
        let started = Instant::now();
        let mut device_changes = 0u32;

        // ── audio loop: no allocation, locks or logging below this line ──
        while !stop.load(Ordering::Relaxed) {
            // Swap in streams the control thread prepared.
            while let Ok(msg) = to_audio_rx.pop() {
                match msg {
                    ToAudio::Capture(mut s, conv) => {
                        if s.start().is_ok() {
                            let old_conv = adapter.swap_capture(s.stream_format(), conv);
                            if let Some(old) = capture.replace(s) {
                                let _ = garbage_tx.push(Garbage::Stream(old));
                            }
                            let _ = garbage_tx.push(Garbage::Conv(old_conv));
                            device_changes += 1;
                        } else {
                            let _ = garbage_tx.push(Garbage::Stream(s));
                            let _ = garbage_tx.push(Garbage::Conv(conv));
                            need_capture.store(true, Ordering::Release);
                        }
                    }
                    ToAudio::Render(mut s, a) => {
                        if s.prefill_silence().is_ok() && s.start().is_ok() {
                            if let Some(old) = render.replace(s) {
                                let _ = garbage_tx.push(Garbage::Stream(old));
                            }
                            let old_a = std::mem::replace(&mut adapter, a);
                            let _ = garbage_tx.push(Garbage::Adapter(old_a));
                            if capture.is_none() {
                                adapter.capture_lost();
                            }
                            device_changes += 1;
                        } else {
                            let _ = garbage_tx.push(Garbage::Stream(s));
                            let _ = garbage_tx.push(Garbage::Adapter(a));
                        }
                    }
                }
            }

            // (WaitForMultipleObjects rejects duplicate handles, so only live streams are listed.)
            let mut all = [wake; 3];
            let mut n = 0;
            for ev in [
                capture.as_ref().map(|c| c.event()),
                render.as_ref().map(|r| r.event()),
            ]
            .into_iter()
            .flatten()
            {
                all[n] = ev;
                n += 1;
            }
            all[n] = wake;
            let r = unsafe { WaitForMultipleObjects(&all[..=n], false, 100) };
            if r == WAIT_TIMEOUT {
                continue;
            }
            // Capture: drain every pending packet (cheap when there are none), whichever event fired.
            if let Some(c) = capture.as_mut() {
                if c.drain_capture(&mut cap_scratch, |samples| {
                    adapter.on_capture(samples, proc)
                })
                .is_err()
                {
                    // Device gone: keep rendering silence so call apps keep their mic.
                    adapter.capture_lost();
                    if let Some(old) = capture.take() {
                        let _ = garbage_tx.push(Garbage::Stream(old));
                    }
                    need_capture.store(true, Ordering::Release);
                    unsafe {
                        let _ = SetEvent(wake);
                    }
                }
            }
            // Render: top up whatever the device has room for (nothing to send without VB-CABLE).
            match render.as_mut() {
                Some(r) => {
                    if r.fill_render(&mut ren_scratch, |out| adapter.on_render(out))
                        .is_err()
                    {
                        need_capture.store(true, Ordering::Release); // control thread rebuilds both
                        unsafe {
                            let _ = SetEvent(wake);
                        }
                    }
                }
                None => adapter.discard_output(),
            }
            self.shared
                .underruns
                .store(adapter.stats.underruns, Ordering::Relaxed);
            self.shared
                .overruns
                .store(adapter.stats.overruns, Ordering::Relaxed);
        }
        // ── end of audio loop ──

        if let Some(r) = render.as_mut() {
            let _ = r.stop();
        }
        if let Some(c) = capture.as_mut() {
            let _ = c.stop();
        }
        ctl_stop.store(true, Ordering::Release);
        unsafe {
            let _ = SetEvent(wake);
        }
        let _ = ctl.join();
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(wake);
        }
        Ok(RunStats {
            adapter: adapter.stats,
            seconds: started.elapsed().as_secs_f64(),
            device_changes,
        })
    }
}

/// A HANDLE we promise to use correctly across threads (Win32 event handles are thread-agnostic).
#[derive(Clone, Copy)]
struct SendHandle(HANDLE);
// SAFETY: kernel event handles may be waited on / signalled from any thread.
unsafe impl Send for SendHandle {}

/// The render stream, or `None` when VB-CABLE ("CABLE Input") isn't installed.
fn open_render(cfg: &WasapiConfig) -> anyhow::Result<Option<(Box<Stream>, String)>> {
    let dev = match &cfg.render_id {
        Some(id) => devices::device_by_id(id)?,
        None => match devices::vb_cable_render_device()? {
            Some(d) => d,
            None => return Ok(None),
        },
    };
    let name = devices::friendly_name(&dev).unwrap_or_default();
    Ok(Some((Box::new(Stream::open(&dev, Flow::Render)?), name)))
}

fn open_capture(cfg: &WasapiConfig) -> anyhow::Result<(Box<Stream>, String)> {
    let dev = match cfg.capture_id.as_deref().map(devices::device_by_id) {
        Some(Ok(d)) => d,
        // Remembered device missing → default communications capture device.
        _ => devices::default_capture_device()?,
    };
    let name = devices::friendly_name(&dev).unwrap_or_default();
    Ok((Box::new(Stream::open(&dev, Flow::Capture)?), name))
}

fn publish_latency(
    shared: &BackendShared,
    cap: Option<&Stream>,
    ren: Option<&Stream>,
    a: &StreamAdapter,
) {
    let dev_ms =
        cap.map(|c| c.period_ms()).unwrap_or(0.0) + ren.map(|r| r.period_ms()).unwrap_or(0.0);
    shared
        .device_latency_us
        .store((dev_ms * 1000.0) as u32, Ordering::Relaxed);
    shared
        .buffer_latency_us
        .store((a.io_latency_ms() * 1000.0) as u32, Ordering::Relaxed);
    if let Some(c) = cap {
        shared
            .capture_low_latency
            .store(c.low_latency(), Ordering::Relaxed);
    }
    if let Some(r) = ren {
        shared
            .render_low_latency
            .store(r.low_latency(), Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn control_loop(
    cfg: WasapiConfig,
    shared: Arc<BackendShared>,
    stop: Arc<AtomicBool>,
    need_capture: Arc<AtomicBool>,
    to_audio: &mut rtrb::Producer<ToAudio>,
    garbage: &mut rtrb::Consumer<Garbage>,
    wake: SendHandle,
    on_idle: Option<Box<dyn Fn(bool) + Send>>,
    fill_ms: f32,
) {
    let Ok(_com) = com::ComGuard::mta() else {
        return;
    };
    let changes = Arc::new(AtomicBool::new(false));
    // Keep the registration alive for the life of this thread.
    let _watcher =
        notify::DeviceWatcher::register(changes.clone(), cfg.capture_id.clone(), wake.0).ok();
    let mut idle = IdleTracker::new(Duration::from_secs(60));
    let mut last_poll = Instant::now();
    let mut retry_at: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        // Drop what the audio thread handed back.
        while let Ok(g) = garbage.pop() {
            drop(g);
        }
        let device_event = changes.swap(false, Ordering::AcqRel);
        let lost = need_capture.swap(false, Ordering::AcqRel);
        if device_event || lost || retry_at.is_some_and(|t| Instant::now() >= t) {
            retry_at = None;
            shared.device_changes.fetch_add(1, Ordering::Relaxed);
            // Rebuild capture (the common case: unplug, default change, preferred device back).
            match open_capture(&cfg) {
                Ok((s, name)) => {
                    let conv = StreamAdapter::prepare_capture_conv(s.stream_format().rate);
                    *shared.capture_name.lock().unwrap() = name;
                    *shared.capture_format.lock().unwrap() = Some(s.stream_format());
                    shared
                        .capture_low_latency
                        .store(s.low_latency(), Ordering::Relaxed);
                    let _ = to_audio.push(ToAudio::Capture(s, conv));
                }
                Err(e) => {
                    log::warn!("capture rebuild failed: {e:#}; retrying in 1 s");
                    retry_at = Some(Instant::now() + Duration::from_secs(1));
                }
            }
            // Render (VB-CABLE) rarely changes; rebuild it only if it went away.
            if lost && !render_alive(&cfg) {
                add_render(&cfg, &shared, to_audio, fill_ms);
            }
        }
        // VB-CABLE installed while we run: start sending to it (checked once a second below).
        let check_cable = shared.vb_cable_missing.load(Ordering::Relaxed)
            && last_poll.elapsed() >= Duration::from_secs(1)
            && render_alive(&cfg);
        if check_cable {
            add_render(&cfg, &shared, to_audio, fill_ms);
        }
        // "Live in" + idle, once a second.
        if last_poll.elapsed() >= Duration::from_secs(1) {
            let dt = last_poll.elapsed();
            last_poll = Instant::now();
            let sessions = live_sessions().unwrap_or_default();
            let active = sessions.iter().any(|s| s.active);
            *shared.live_in.lock().unwrap() = sessions;
            let was = idle.is_idle();
            let now = idle.update(active, dt);
            if now != was {
                shared.idle.store(now, Ordering::Relaxed);
                if let Some(f) = &on_idle {
                    f(now);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Open the render stream and hand it to the audio thread; records whether VB-CABLE is missing.
fn add_render(
    cfg: &WasapiConfig,
    shared: &BackendShared,
    to_audio: &mut rtrb::Producer<ToAudio>,
    fill_ms: f32,
) {
    match open_render(cfg) {
        Ok(Some((s, name))) => {
            // The new adapter takes over the mic too, so it must expect the mic's format.
            let cap = shared
                .capture_format
                .lock()
                .unwrap()
                .unwrap_or(StreamFormat::ENGINE);
            let a = Box::new(StreamAdapter::new(cap, s.stream_format(), fill_ms));
            *shared.render_name.lock().unwrap() = name;
            shared
                .render_low_latency
                .store(s.low_latency(), Ordering::Relaxed);
            if to_audio.push(ToAudio::Render(s, a)).is_ok() {
                shared.vb_cable_missing.store(false, Ordering::Relaxed);
            }
        }
        Ok(None) => shared.vb_cable_missing.store(true, Ordering::Relaxed),
        Err(e) => log::warn!("render rebuild failed: {e:#}"),
    }
}

fn render_alive(cfg: &WasapiConfig) -> bool {
    match &cfg.render_id {
        Some(id) => devices::device_by_id(id).is_ok(),
        None => matches!(devices::vb_cable_render_device(), Ok(Some(_))),
    }
}
