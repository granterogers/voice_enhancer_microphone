//! The `AudioBackend` abstraction and the virtual (simulated-clock) backend used by tests, the soak
//! test, `--self-test`, and CI runners without audio hardware.

use crate::adapter::{AdapterStats, BlockProcessor, StreamAdapter, StreamFormat};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

/// Summary returned when a backend stops.
#[derive(Clone, Debug, Default, Serialize)]
pub struct RunStats {
    pub adapter: AdapterStats,
    pub seconds: f64,
    pub device_changes: u32,
}

/// A source of capture audio and a sink for rendered audio, driving a [`BlockProcessor`].
pub trait AudioBackend {
    fn name(&self) -> &str;
    /// Run until `stop` is set (or the backend's own end condition). Blocks the calling thread,
    /// which becomes the audio thread.
    fn run(&mut self, proc: &mut dyn BlockProcessor, stop: &AtomicBool)
        -> anyhow::Result<RunStats>;
}

/// Something scheduled to happen during a simulation.
#[derive(Clone, Copy, Debug)]
pub enum SimEvent {
    /// Capture device disappears for `dur_s` seconds and comes back with the same format.
    Unplug { at_s: f64, dur_s: f64 },
    /// Capture device is replaced by one with a different format.
    CaptureFormat { at_s: f64, format: StreamFormat },
}

#[derive(Clone, Debug)]
pub struct SimConfig {
    pub capture: StreamFormat,
    pub render: StreamFormat,
    /// Clock error of each device in ppm (positive = runs fast).
    pub capture_ppm: f64,
    pub render_ppm: f64,
    pub capture_period_ms: f64,
    pub render_period_ms: f64,
    /// Max random wake-up jitter of each event, ms.
    pub jitter_ms: f64,
    pub duration_s: f64,
    pub target_fill_ms: f32,
    pub events: Vec<SimEvent>,
    pub seed: u64,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            capture: StreamFormat {
                rate: 48_000,
                channels: 1,
            },
            render: StreamFormat {
                rate: 48_000,
                channels: 2,
            },
            capture_ppm: 0.0,
            render_ppm: 0.0,
            capture_period_ms: 10.0,
            render_period_ms: 10.0,
            jitter_ms: 0.0,
            duration_s: 10.0,
            target_fill_ms: 10.0,
            events: Vec::new(),
            seed: 1,
        }
    }
}

/// Fills interleaved capture frames for the given format; called with the device time (s).
pub type Source<'a> = dyn FnMut(&mut [f32], StreamFormat, f64) + 'a;
/// Receives interleaved render frames.
pub type Sink<'a> = dyn FnMut(&[f32], StreamFormat) + 'a;

/// Hook called after every capture callback with the adapter and the simulated time.
pub type CaptureHook<'a> = Box<dyn FnMut(&mut StreamAdapter, f64) + 'a>;

/// Optional callbacks for [`simulate`].
#[derive(Default)]
pub struct SimHooks<'a> {
    /// Called after every capture callback with the adapter and the simulated time.
    pub on_capture: Option<CaptureHook<'a>>,
    /// Called with `true` before and `false` after a simulated device rebuild (which a real
    /// backend performs off the audio thread).
    pub on_device_change: Option<Box<dyn FnMut(bool) + 'a>>,
}

/// Discrete-event simulation of a capture clock and a render clock driving the shared
/// [`StreamAdapter`]. Runs as fast as the processor allows.
pub fn simulate(
    cfg: &SimConfig,
    proc: &mut dyn BlockProcessor,
    source: &mut Source<'_>,
    sink: &mut Sink<'_>,
    hooks: &mut SimHooks<'_>,
    stop: &AtomicBool,
) -> RunStats {
    let dev_change = |on: bool, h: &mut SimHooks<'_>| {
        if let Some(f) = h.on_device_change.as_mut() {
            f(on)
        }
    };
    let mut rng = cfg.seed.max(1);
    let mut rand = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 11) as f64 / (1u64 << 53) as f64
    };
    proc.prepare_thread();
    let mut ad = StreamAdapter::new(cfg.capture, cfg.render, cfg.target_fill_ms);
    let mut cap_fmt = cfg.capture;
    let cap_frames =
        |f: StreamFormat| (f.rate as f64 * cfg.capture_period_ms * 1e-3).round() as usize;
    let ren_frames = (cfg.render.rate as f64 * cfg.render_period_ms * 1e-3).round() as usize;
    let mut cap_buf = vec![0.0f32; cap_frames(cap_fmt) * cap_fmt.channels as usize * 8];
    let mut ren_buf = vec![0.0f32; ren_frames * cfg.render.channels as usize];
    // Nominal event times (device clocks) in real seconds.
    let cap_dt =
        |f: StreamFormat, n: usize| n as f64 / (f.rate as f64 * (1.0 + cfg.capture_ppm * 1e-6));
    let ren_dt = ren_frames as f64 / (cfg.render.rate as f64 * (1.0 + cfg.render_ppm * 1e-6));
    let mut t_cap = cap_dt(cap_fmt, cap_frames(cap_fmt));
    let mut t_ren = ren_dt;
    let mut j_cap = 0.0;
    let mut j_ren = 0.0;
    let mut cap_dev_time = 0.0f64;
    let mut unplugged_until: Option<f64> = None;
    let mut events = cfg.events.clone();
    events.sort_by(|a, b| ev_time(a).total_cmp(&ev_time(b)));
    let mut ev_i = 0;
    let mut device_changes = 0;
    let mut warm_tracked = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let tc = t_cap + j_cap;
        let tr = t_ren + j_ren;
        let now = tc.min(tr);
        if now > cfg.duration_s {
            break;
        }
        if !warm_tracked && now > 2.0 {
            ad.track_fill_extremes(true);
            warm_tracked = true;
        }
        while ev_i < events.len() && ev_time(&events[ev_i]) <= now {
            dev_change(true, hooks);
            match events[ev_i] {
                SimEvent::Unplug { at_s, dur_s } => {
                    ad.capture_lost();
                    unplugged_until = Some(at_s + dur_s);
                }
                SimEvent::CaptureFormat { format, .. } => {
                    cap_fmt = format;
                    let need = cap_frames(cap_fmt) * cap_fmt.channels as usize * 8;
                    if cap_buf.len() < need {
                        cap_buf.resize(need, 0.0);
                    }
                    ad.capture_restored(cap_fmt);
                    t_cap = now + cap_dt(cap_fmt, cap_frames(cap_fmt));
                    device_changes += 1;
                }
            }
            dev_change(false, hooks);
            ev_i += 1;
        }
        if let Some(u) = unplugged_until {
            if now >= u {
                unplugged_until = None;
                dev_change(true, hooks);
                ad.capture_restored(cap_fmt);
                dev_change(false, hooks);
                device_changes += 1;
            }
        }
        if tc <= tr {
            let n = cap_frames(cap_fmt);
            if unplugged_until.is_none() {
                let buf = &mut cap_buf[..n * cap_fmt.channels as usize];
                source(buf, cap_fmt, cap_dev_time);
                ad.on_capture(buf, proc);
                if let Some(f) = hooks.on_capture.as_mut() {
                    f(&mut ad, now);
                }
            }
            cap_dev_time += n as f64 / cap_fmt.rate as f64;
            t_cap += cap_dt(cap_fmt, n);
            j_cap = rand() * cfg.jitter_ms * 1e-3;
        } else {
            ad.on_render(&mut ren_buf);
            sink(&ren_buf, cfg.render);
            t_ren += ren_dt;
            j_ren = rand() * cfg.jitter_ms * 1e-3;
        }
    }
    RunStats {
        adapter: ad.stats,
        seconds: cfg.duration_s,
        device_changes,
    }
}

fn ev_time(e: &SimEvent) -> f64 {
    match e {
        SimEvent::Unplug { at_s, .. } => *at_s,
        SimEvent::CaptureFormat { at_s, .. } => *at_s,
    }
}

/// [`AudioBackend`] wrapper around [`simulate`] with a synthetic voice-like source.
pub struct VirtualBackend {
    pub cfg: SimConfig,
    pub rendered_rms: f64,
}

impl VirtualBackend {
    pub fn new(cfg: SimConfig) -> Self {
        Self {
            cfg,
            rendered_rms: 0.0,
        }
    }
}

impl AudioBackend for VirtualBackend {
    fn name(&self) -> &str {
        "virtual"
    }
    fn run(
        &mut self,
        proc: &mut dyn BlockProcessor,
        stop: &AtomicBool,
    ) -> anyhow::Result<RunStats> {
        let mut acc = 0.0f64;
        let mut n = 0u64;
        let mut src = |buf: &mut [f32], f: StreamFormat, t0: f64| {
            let ch = f.channels as usize;
            for (i, frame) in buf.chunks_mut(ch).enumerate() {
                let t = t0 + i as f64 / f.rate as f64;
                let v = crate::testsig::voice_like(t) as f32;
                frame.iter_mut().for_each(|s| *s = v);
            }
        };
        let mut sink = |buf: &[f32], _f: StreamFormat| {
            for &v in buf {
                acc += (v as f64) * (v as f64);
            }
            n += buf.len() as u64;
        };
        let stats = simulate(
            &self.cfg,
            proc,
            &mut src,
            &mut sink,
            &mut SimHooks::default(),
            stop,
        );
        self.rendered_rms = if n > 0 { (acc / n as f64).sqrt() } else { 0.0 };
        Ok(stats)
    }
}
