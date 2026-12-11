//! Device-independent stream adapter shared by every backend (real WASAPI and the virtual test
//! backend), so the exact code that runs on Windows is exercised in CI.
//!
//! capture (any rate / channels / period) → downmix → sinc resample to 48 kHz → 480-sample blocks →
//! engine → Hermite drift resampler (PI-controlled ratio, ±0.3 %) → sinc to the render rate →
//! output ring (target fill, default 10 ms) → render (any period / channels).

use resona_ai::HOP;
use resona_dsp::resample::{DriftController, Hermite, Sinc};
use resona_dsp::smooth::Smoothed;
use resona_dsp::SAMPLE_RATE;
use serde::Serialize;

/// Something that turns one 480-sample 48 kHz block into another.
pub trait BlockProcessor {
    fn process_block(&mut self, input: &[f32], output: &mut [f32]);
    /// Called once on a thread that is about to become the audio thread, before its real-time
    /// loop: do any one-off per-thread set-up that would otherwise allocate on first use.
    fn prepare_thread(&mut self) {}
}

impl BlockProcessor for crate::engine::Engine {
    fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        crate::engine::Engine::process_block(self, input, output)
    }
    fn prepare_thread(&mut self) {
        crate::engine::Engine::prepare_thread(self)
    }
}

/// Identity processor (tests, idle).
pub struct Passthrough;
impl BlockProcessor for Passthrough {
    fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        output.copy_from_slice(input);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct StreamFormat {
    pub rate: u32,
    pub channels: u16,
}

impl StreamFormat {
    pub const ENGINE: StreamFormat = StreamFormat {
        rate: 48_000,
        channels: 1,
    };
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct AdapterStats {
    pub underruns: u64,
    pub overruns: u64,
    pub blocks: u64,
    pub capture_frames: u64,
    pub render_frames: u64,
    pub fill_ms: f32,
    pub ratio: f64,
    pub min_fill_ms: f32,
    pub max_fill_ms: f32,
    /// Extremes of the drift controller's smoothed fill (the controlled variable), after warm-up.
    pub ctl_min_fill_ms: f32,
    pub ctl_max_fill_ms: f32,
}

const CHUNK: usize = 1024;

/// Fixed-capacity mono FIFO. Overflow drops the oldest samples.
struct Ring {
    buf: Vec<f32>,
    head: usize,
    len: usize,
    overruns: u64,
}

impl Ring {
    fn new(cap: usize) -> Self {
        Self {
            buf: vec![0.0; cap.max(1)],
            head: 0,
            len: 0,
            overruns: 0,
        }
    }
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
    fn push(&mut self, x: &[f32]) {
        let cap = self.buf.len();
        for &v in x {
            if self.len == cap {
                self.overruns += 1;
                self.head = (self.head + 1) % cap;
                self.len -= 1;
            }
            let tail = (self.head + self.len) % cap;
            self.buf[tail] = v;
            self.len += 1;
        }
    }
    fn push_zeros(&mut self, n: usize) {
        for _ in 0..n.min(self.buf.len() - self.len) {
            let tail = (self.head + self.len) % self.buf.len();
            self.buf[tail] = 0.0;
            self.len += 1;
        }
    }
    #[inline]
    fn pop(&mut self) -> Option<f32> {
        if self.len == 0 {
            return None;
        }
        let v = self.buf[self.head];
        self.head = (self.head + 1) % self.buf.len();
        self.len -= 1;
        Some(v)
    }
}
const RING_MS: f32 = 200.0;
/// Samples the Hermite drift resampler holds back (interpolation history), rounded up.
const HERMITE_HISTORY: usize = 4;

pub struct StreamAdapter {
    cap: StreamFormat,
    ren: StreamFormat,
    in_conv: Option<Sinc>,
    out_conv: Option<Sinc>,
    mono: Vec<f32>,
    conv: Vec<f32>,
    acc: [f32; HOP],
    acc_n: usize,
    block_out: [f32; HOP],
    drift: Hermite,
    ctl: DriftController,
    drift_out: Vec<f32>,
    ren_tmp: Vec<f32>,
    ring: Ring,
    target_fill: usize,
    primed: bool,
    capture_live: bool,
    fade: Smoothed,
    pub stats: AdapterStats,
    track_minmax: bool,
}

impl StreamAdapter {
    pub fn new(capture: StreamFormat, render: StreamFormat, target_fill_ms: f32) -> Self {
        let ring_len = (RING_MS * 1e-3 * render.rate as f32) as usize;
        let mut a = Self {
            cap: capture,
            ren: render,
            in_conv: None,
            out_conv: None,
            mono: vec![0.0; CHUNK],
            conv: vec![0.0; CHUNK * 8],
            acc: [0.0; HOP],
            acc_n: 0,
            block_out: [0.0; HOP],
            drift: Hermite::new(HOP * 4),
            ctl: DriftController::new(target_fill_ms as f64 * 1e-3 * SAMPLE_RATE as f64, 0.003),
            drift_out: vec![0.0; HOP * 2],
            ren_tmp: vec![0.0; HOP * 10],
            ring: Ring::new(ring_len),
            target_fill: (target_fill_ms * 1e-3 * render.rate as f32) as usize,
            primed: false,
            capture_live: true,
            fade: Smoothed::new(0.0, 10.0, render.rate as f32),
            stats: AdapterStats {
                ratio: 1.0,
                min_fill_ms: f32::MAX,
                ctl_min_fill_ms: f32::MAX,
                ..Default::default()
            },
            track_minmax: false,
        };
        a.set_capture_format(capture);
        a.set_render_format(render);
        a
    }

    pub fn capture_format(&self) -> StreamFormat {
        self.cap
    }
    pub fn render_format(&self) -> StreamFormat {
        self.ren
    }
    /// Buffering latency added by the adapter (target ring fill + resampler look-ahead), in ms.
    pub fn io_latency_ms(&self) -> f32 {
        let mut ms = self.target_fill as f32 / self.ren.rate as f32 * 1e3;
        if let Some(s) = &self.in_conv {
            ms += s.latency_in() as f32 / self.cap.rate as f32 * 1e3;
        }
        if let Some(s) = &self.out_conv {
            ms += s.latency_in() as f32 / SAMPLE_RATE * 1e3;
        }
        ms
    }

    pub fn set_capture_format(&mut self, f: StreamFormat) {
        self.cap = StreamFormat {
            rate: f.rate.max(1),
            channels: f.channels.max(1),
        };
        self.in_conv = if f.rate != 48_000 {
            Some(Sinc::new(f.rate as f64, SAMPLE_RATE as f64, CHUNK * 2))
        } else {
            None
        };
        self.acc_n = 0;
    }

    pub fn set_render_format(&mut self, f: StreamFormat) {
        self.ren = StreamFormat {
            rate: f.rate.max(1),
            channels: f.channels.max(1),
        };
        self.out_conv = if f.rate != 48_000 {
            Some(Sinc::new(SAMPLE_RATE as f64, f.rate as f64, HOP * 4))
        } else {
            None
        };
        let ring_len = (RING_MS * 1e-3 * f.rate as f32) as usize;
        if ring_len != self.ring.buf.len() {
            // Only on a device change, off the hot path.
            self.ring = Ring::new(ring_len);
        }
        self.ring.clear();
        self.target_fill = (self.ctl.target() / SAMPLE_RATE as f64 * f.rate as f64) as usize;
        self.primed = false;
        self.fade = Smoothed::new(0.0, 10.0, f.rate as f32);
        self.ctl.reset();
    }

    /// Track min/max fill after warm-up (for drift tests).
    pub fn track_fill_extremes(&mut self, on: bool) {
        self.track_minmax = on;
        self.stats.min_fill_ms = f32::MAX;
        self.stats.max_fill_ms = 0.0;
        self.stats.ctl_min_fill_ms = f32::MAX;
        self.stats.ctl_max_fill_ms = 0.0;
    }

    /// The capture device went away: keep rendering silence (so call apps keep their mic) and
    /// stop counting underruns until it returns.
    pub fn capture_lost(&mut self) {
        self.capture_live = false;
        self.fade.set(0.0);
    }

    /// Capture is back (possibly with a new format): re-prime and fade in over ~30 ms.
    pub fn capture_restored(&mut self, f: StreamFormat) {
        self.set_capture_format(f);
        self.capture_live = true;
        self.primed = false;
        self.ring.clear();
        self.ctl.reset();
    }

    /// Build the input converter for a capture rate. Allocates: call off the audio thread and pass
    /// the result to [`swap_capture`](Self::swap_capture).
    pub fn prepare_capture_conv(rate: u32) -> Option<Sinc> {
        (rate != 48_000).then(|| Sinc::new(rate as f64, SAMPLE_RATE as f64, CHUNK * 2))
    }

    /// Real-time-safe version of [`capture_restored`](Self::capture_restored): installs a converter
    /// prepared off the audio thread and hands back the old one, to be dropped elsewhere.
    pub fn swap_capture(&mut self, f: StreamFormat, conv: Option<Sinc>) -> Option<Sinc> {
        self.cap = StreamFormat {
            rate: f.rate.max(1),
            channels: f.channels.max(1),
        };
        let old = std::mem::replace(&mut self.in_conv, conv);
        self.acc_n = 0;
        self.capture_live = true;
        self.primed = false;
        self.ring.clear();
        self.ctl.reset();
        old
    }

    fn fill48(&self) -> f64 {
        self.ring.len as f64 * SAMPLE_RATE as f64 / self.ren.rate as f64
    }

    fn deliver_block(&mut self) {
        if !self.primed {
            // Pre-fill the output ring with the target amount of silence, plus the few samples
            // the Hermite drift resampler keeps back as interpolation history; without them the
            // fill sits 3 samples under target until the drift controller catches up, and one
            // jittered pair of render callbacks between two captures underruns at start-up.
            self.ring.clear();
            self.ring.push_zeros(self.target_fill + HERMITE_HISTORY);
            self.primed = true;
            self.fade.set(1.0);
        }
        let ratio = self.ctl.update(self.fill48());
        self.stats.ratio = ratio;
        if self.track_minmax {
            let f = (self.ctl.smoothed_fill() / SAMPLE_RATE as f64 * 1e3) as f32;
            self.stats.ctl_min_fill_ms = self.stats.ctl_min_fill_ms.min(f);
            self.stats.ctl_max_fill_ms = self.stats.ctl_max_fill_ms.max(f);
        }
        self.drift.push(&self.block_out);
        loop {
            let n = self.drift.pull(&mut self.drift_out, ratio);
            if n == 0 {
                break;
            }
            if let Some(conv) = self.out_conv.as_mut() {
                let mut off = 0;
                loop {
                    let pushed = conv.push(&self.drift_out[off..n]);
                    off += pushed;
                    let m = conv.pull(&mut self.ren_tmp);
                    self.ring.push(&self.ren_tmp[..m]);
                    if off >= n || (pushed == 0 && m == 0) {
                        break;
                    }
                }
            } else {
                self.ring.push(&self.drift_out[..n]);
            }
        }
        self.stats.overruns = self.ring.overruns;
        self.stats.blocks += 1;
    }

    /// Feed interleaved capture frames.
    pub fn on_capture(&mut self, interleaved: &[f32], proc: &mut dyn BlockProcessor) {
        let ch = self.cap.channels as usize;
        let frames = interleaved.len() / ch;
        self.stats.capture_frames += frames as u64;
        let mut f0 = 0;
        while f0 < frames {
            let n = (frames - f0).min(CHUNK);
            let inv = 1.0 / ch as f32;
            for i in 0..n {
                let base = (f0 + i) * ch;
                let mut s = 0.0;
                for c in 0..ch {
                    s += interleaved[base + c];
                }
                self.mono[i] = s * inv;
            }
            f0 += n;
            let m = if let Some(conv) = self.in_conv.as_mut() {
                let mut produced = 0;
                let mut off = 0;
                loop {
                    let pushed = conv.push(&self.mono[off..n]);
                    off += pushed;
                    let got = conv.pull(&mut self.conv[produced..]);
                    produced += got;
                    if off >= n || (pushed == 0 && got == 0) || produced >= self.conv.len() {
                        break;
                    }
                }
                produced
            } else {
                self.conv[..n].copy_from_slice(&self.mono[..n]);
                n
            };
            for i in 0..m {
                self.acc[self.acc_n] = self.conv[i];
                self.acc_n += 1;
                if self.acc_n == HOP {
                    self.acc_n = 0;
                    proc.process_block(&self.acc, &mut self.block_out);
                    self.deliver_block();
                }
            }
        }
    }

    /// Drop everything waiting for the render device. For when there is no render device (VB-CABLE
    /// not installed yet): capture keeps the engine, meters and calibration running.
    pub fn discard_output(&mut self) {
        self.ring.clear();
    }

    /// Fill interleaved render frames from the output ring.
    pub fn on_render(&mut self, out: &mut [f32]) {
        let ch = self.ren.channels as usize;
        let frames = out.len() / ch;
        self.stats.render_frames += frames as u64;
        let mut short = false;
        for f in 0..frames {
            let v = match self.ring.pop() {
                Some(v) => v,
                None => {
                    short = true;
                    0.0
                }
            };
            let g = self.fade.next();
            let y = v * g;
            for c in 0..ch {
                out[f * ch + c] = y;
            }
        }
        if short && self.primed && self.capture_live {
            self.stats.underruns += 1;
        }
        let fill_ms = self.ring.len as f32 / self.ren.rate as f32 * 1e3;
        self.stats.fill_ms = fill_ms;
        if self.track_minmax {
            self.stats.min_fill_ms = self.stats.min_fill_ms.min(fill_ms);
            self.stats.max_fill_ms = self.stats.max_fill_ms.max(fill_ms);
        }
    }
}
