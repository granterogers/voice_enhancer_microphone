//! The neural stage: denoiser + VAD, run inline on the audio thread or on an inference worker.
//!
//! Worker mode adds a fixed one-block pipeline delay: block *n* is handed to the worker and the
//! result of block *n−1* is collected. Results carry sequence numbers so a late result is never
//! played out of order; if the worker misses its deadline the block fades to silence (never the
//! raw microphone: that would be a burst of room noise) and the miss is counted.

use crate::delay::DelayLine;
use resona_ai::bench::{time_calls, Timing};
use resona_ai::{Denoiser, DenoiserKind, SileroVad, Vad, HOP};
use resona_dsp::resample::Decimate3;
use resona_dsp::smooth::BypassFade;
use resona_dsp::SAMPLE_RATE;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MlMode {
    /// Decide from a warm-up benchmark (inline only if real-time safe and p99 < 3 ms).
    #[default]
    Auto,
    Inline,
    Worker,
    /// Deterministic emulation of an always-on-time worker (offline processing): same one-block
    /// delay, computed on the calling thread.
    Sync,
    /// Worker thread, but the caller waits for each result (simulations faster than real time).
    Lockstep,
}

#[derive(Clone, Copy)]
struct Job {
    seq: u64,
    data: [f32; HOP],
    vad: f32,
    /// Denoiser attenuation limit for this block (dB, 100 = none).
    atten: f32,
}

impl Job {
    const EMPTY: Job = Job {
        seq: 0,
        data: [0.0; HOP],
        vad: -1.0,
        atten: 100.0,
    };
}

/// Counters shared with the UI.
#[derive(Default)]
pub struct MlStats {
    pub late_blocks: AtomicU64,
    pub worker_busy_ns: AtomicU64,
}

struct WorkerLink {
    jobs: rtrb::Producer<Job>,
    results: rtrb::Consumer<Job>,
    vad_samples: Option<rtrb::Producer<f32>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    lockstep: bool,
}

impl Drop for WorkerLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

enum Den {
    Inline(Box<dyn Denoiser>),
    Worker(WorkerLink),
    Sync {
        den: Box<dyn Denoiser>,
        pending: Box<Job>,
        has: bool,
    },
}

enum VadLink {
    None,
    /// Silero runs on the worker; probability published through an atomic.
    Async {
        prob: Arc<AtomicU32>,
    },
    Sync(Box<SileroVad>),
}

pub struct MlStage {
    den: Den,
    vad: VadLink,
    kind: DenoiserKind,
    seq: u64,
    latency: usize,
    dry: DelayLine,
    dry_buf: [f32; HOP],
    dec: Decimate3,
    dec_buf: [f32; HOP / 3],
    fade: BypassFade,
    last_out: f32,
    /// Attenuation limit sent with each block (dB).
    atten: f32,
    last_vad: f32,
    stats: Arc<MlStats>,
    decision: String,
    /// VAD-only worker used when the denoiser runs inline.
    vad_worker: Option<WorkerLink>,
}

/// Worker thread body.
#[allow(clippy::too_many_arguments)] // each argument is one end of a channel the thread owns
fn worker_loop(
    mut den: Option<Box<dyn Denoiser>>,
    mut vad: Option<Box<dyn Vad>>,
    mut jobs: rtrb::Consumer<Job>,
    mut results: rtrb::Producer<Job>,
    mut vad_in: Option<rtrb::Consumer<f32>>,
    prob: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    stats: Arc<MlStats>,
) {
    resona_dsp::util::enable_flush_to_zero();
    let mut dec = Decimate3::new();
    let mut d16 = [0.0f32; HOP / 3];
    let mut vbuf = [0.0f32; 512];
    let mut atten = f32::NAN;
    while !stop.load(Ordering::Acquire) {
        let mut worked = false;
        while let Ok(mut job) = jobs.pop() {
            let t = Instant::now();
            if let Some(d) = den.as_mut() {
                if job.atten != atten {
                    d.set_attenuation_limit_db(job.atten);
                    atten = job.atten;
                }
                d.process(&mut job.data);
            }
            if let Some(v) = vad.as_mut() {
                let n = dec.process(&job.data, &mut d16);
                if let Some(p) = v.push(&d16[..n]) {
                    prob.store(p.to_bits(), Ordering::Release);
                    job.vad = p;
                }
            }
            let _ = results.push(job);
            stats
                .worker_busy_ns
                .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
            worked = true;
        }
        if let (Some(rx), Some(v)) = (vad_in.as_mut(), vad.as_mut()) {
            let n = rx.slots().min(vbuf.len());
            if n > 0 {
                if let Ok(chunk) = rx.read_chunk(n) {
                    let (a, b) = chunk.as_slices();
                    vbuf[..a.len()].copy_from_slice(a);
                    vbuf[a.len()..a.len() + b.len()].copy_from_slice(b);
                    chunk.commit_all();
                }
                if let Some(p) = v.push(&vbuf[..n]) {
                    prob.store(p.to_bits(), Ordering::Release);
                }
                worked = true;
            }
        }
        if !worked {
            std::thread::sleep(Duration::from_micros(500));
        }
    }
}

fn spawn_worker(
    den: Option<Box<dyn Denoiser>>,
    vad: Option<Box<dyn Vad>>,
    with_vad_ring: bool,
    prob: Arc<AtomicU32>,
    stats: Arc<MlStats>,
    lockstep: bool,
) -> WorkerLink {
    let (jobs_tx, jobs_rx) = rtrb::RingBuffer::<Job>::new(8);
    let (res_tx, res_rx) = rtrb::RingBuffer::<Job>::new(8);
    let (vad_tx, vad_rx) = if with_vad_ring {
        let (a, b) = rtrb::RingBuffer::<f32>::new(16_000);
        (Some(a), Some(b))
    } else {
        (None, None)
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let handle = std::thread::Builder::new()
        .name("resona-inference".into())
        .spawn(move || worker_loop(den, vad, jobs_rx, res_tx, vad_rx, prob, stop2, stats))
        .expect("spawn inference worker");
    WorkerLink {
        jobs: jobs_tx,
        results: res_rx,
        vad_samples: vad_tx,
        stop,
        handle: Some(handle),
        lockstep,
    }
}

/// Benchmark a denoiser over `n` blocks of synthetic noisy audio.
pub fn benchmark_denoiser(d: &mut dyn Denoiser, warm: usize, n: usize) -> Timing {
    let mut buf = [0.0f32; HOP];
    let mut s = 1u32;
    time_calls(warm, n, |i| {
        for (j, x) in buf.iter_mut().enumerate() {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            *x = (s as f32 / u32::MAX as f32 - 0.5) * 0.02
                + ((i * HOP + j) as f32 * 0.03).sin() * 0.1;
        }
        d.process(&mut buf);
    })
}

impl MlStage {
    /// Build the stage. May take ~1–2 s (model load + warm-up benchmark): call off the audio thread.
    pub fn build(
        kind: DenoiserKind,
        atten_db: f32,
        mode: MlMode,
        with_vad: bool,
    ) -> anyhow::Result<Self> {
        let mut den = resona_ai::make_denoiser(kind, atten_db)?;
        let stats = Arc::new(MlStats::default());
        let prob = Arc::new(AtomicU32::new(0f32.to_bits()));
        let (mode, decision) = match mode {
            MlMode::Auto => {
                // 2 s warm-up benchmark (200 blocks).
                let t = benchmark_denoiser(den.as_mut(), 20, 200);
                den.reset();
                let inline = den.realtime_safe() && t.p99_ms < 3.0;
                let why = format!(
                    "{}: p99 {:.2} ms, max {:.2} ms, realtime-safe {} → {}",
                    den.name(),
                    t.p99_ms,
                    t.max_ms,
                    den.realtime_safe(),
                    if inline {
                        "inline on audio thread"
                    } else {
                        "inference worker (+10 ms)"
                    }
                );
                log::info!("ML placement: {why}");
                (
                    if inline {
                        MlMode::Inline
                    } else {
                        MlMode::Worker
                    },
                    why,
                )
            }
            m => (m, format!("{}: forced {:?}", den.name(), m)),
        };
        let dlat = den.latency();
        let vad_box = || -> anyhow::Result<Option<Box<dyn Vad>>> {
            Ok(if with_vad {
                Some(Box::new(SileroVad::new()?) as Box<dyn Vad>)
            } else {
                None
            })
        };
        let (den, vad, latency) = match mode {
            MlMode::Inline => {
                let (vl, link) = if with_vad {
                    let link =
                        spawn_worker(None, vad_box()?, true, prob.clone(), stats.clone(), false);
                    (VadLink::Async { prob: prob.clone() }, Some(link))
                } else {
                    (VadLink::None, None)
                };
                let mut s = Self::assemble(Den::Inline(den), vl, kind, dlat, stats, decision);
                s.vad_worker = link;
                return Ok(s);
            }
            MlMode::Worker | MlMode::Lockstep => {
                let link = spawn_worker(
                    Some(den),
                    vad_box()?,
                    false,
                    prob.clone(),
                    stats.clone(),
                    mode == MlMode::Lockstep,
                );
                (
                    Den::Worker(link),
                    if with_vad {
                        VadLink::Async { prob }
                    } else {
                        VadLink::None
                    },
                    dlat + HOP,
                )
            }
            MlMode::Sync => {
                let v = if with_vad {
                    VadLink::Sync(Box::new(SileroVad::new()?))
                } else {
                    VadLink::None
                };
                (
                    Den::Sync {
                        den,
                        pending: Box::new(Job::EMPTY),
                        has: false,
                    },
                    v,
                    dlat + HOP,
                )
            }
            MlMode::Auto => unreachable!(),
        };
        let mut s = Self::assemble(den, vad, kind, latency, stats, decision);
        // The denoiser was built with this limit.
        s.atten = atten_db;
        Ok(s)
    }

    fn assemble(
        den: Den,
        vad: VadLink,
        kind: DenoiserKind,
        latency: usize,
        stats: Arc<MlStats>,
        decision: String,
    ) -> Self {
        Self {
            den,
            vad,
            kind,
            seq: 0,
            latency,
            dry: DelayLine::new(4 * HOP, latency),
            dry_buf: [0.0; HOP],
            dec: Decimate3::new(),
            dec_buf: [0.0; HOP / 3],
            fade: BypassFade::new(true, SAMPLE_RATE),
            last_out: 0.0,
            atten: 100.0,
            last_vad: 0.0,
            stats,
            decision,
            vad_worker: None,
        }
    }

    pub fn kind(&self) -> DenoiserKind {
        self.kind
    }
    /// Latency including the worker pipeline delay, in samples.
    pub fn latency(&self) -> usize {
        self.latency
    }
    pub fn pipeline_delay(&self) -> usize {
        match self.den {
            Den::Inline(_) => 0,
            _ => HOP,
        }
    }
    pub fn decision(&self) -> &str {
        &self.decision
    }
    pub fn stats(&self) -> &Arc<MlStats> {
        &self.stats
    }
    pub fn set_enabled(&mut self, on: bool) {
        self.fade.set_enabled(on);
    }
    /// Attenuation limit (dB, 100 = none). Cheap to change every block: inline and in-thread
    /// denoisers take it at once, a worker with the next block it is sent.
    pub fn set_attenuation_limit_db(&mut self, db: f32) {
        if db == self.atten {
            return;
        }
        self.atten = db;
        match &mut self.den {
            Den::Inline(d) => d.set_attenuation_limit_db(db),
            Den::Sync { den, .. } => den.set_attenuation_limit_db(db),
            Den::Worker(_) => {}
        }
    }
    pub fn vad(&self) -> f32 {
        self.last_vad
    }

    /// Process one 480-sample block in place; returns the newest VAD probability.
    pub fn process(&mut self, buf: &mut [f32]) -> f32 {
        debug_assert_eq!(buf.len(), HOP);
        self.dry.process(buf, &mut self.dry_buf);
        self.seq += 1;
        let seq = self.seq;
        let mut produced_vad = None;
        let atten = self.atten;
        match &mut self.den {
            Den::Inline(d) => d.process(buf),
            Den::Sync { den, pending, has } => {
                let mut job = Job {
                    seq,
                    data: [0.0; HOP],
                    vad: -1.0,
                    atten,
                };
                job.data.copy_from_slice(buf);
                den.process(&mut job.data);
                if *has {
                    buf.copy_from_slice(&pending.data);
                } else {
                    buf.fill(0.0);
                }
                **pending = job;
                *has = true;
            }
            Den::Worker(w) => {
                let mut job = Job {
                    seq,
                    data: [0.0; HOP],
                    vad: -1.0,
                    atten,
                };
                job.data.copy_from_slice(buf);
                let _ = w.jobs.push(job);
                let want = seq - 1;
                let mut got = false;
                if want > 0 {
                    let deadline = if w.lockstep {
                        Some(Instant::now() + Duration::from_secs(5))
                    } else {
                        None
                    };
                    loop {
                        match w.results.pop() {
                            Ok(r) if r.seq == want => {
                                buf.copy_from_slice(&r.data);
                                if r.vad >= 0.0 {
                                    produced_vad = Some(r.vad);
                                }
                                got = true;
                                break;
                            }
                            Ok(_) => continue, // stale (late) result: drop it
                            Err(_) => match deadline {
                                Some(d) if Instant::now() < d => std::thread::yield_now(),
                                _ => break,
                            },
                        }
                    }
                }
                if !got {
                    if want > 0 {
                        self.stats.late_blocks.fetch_add(1, Ordering::Relaxed);
                    }
                    // Fallback: fade from the last delivered sample to silence over 1 ms.
                    let last = self.last_out;
                    for (i, b) in buf.iter_mut().enumerate() {
                        *b = if i < 48 {
                            last * (1.0 - i as f32 / 48.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
        }
        self.last_out = buf[HOP - 1];
        // Bypass crossfade against the aligned dry signal.
        if !self.fade.fully_enabled() {
            self.fade.mix(&self.dry_buf, buf);
        }
        // VAD on the denoised signal.
        match &mut self.vad {
            VadLink::None => {}
            VadLink::Async { prob } => {
                if let Some(link) = self.vad_worker.as_mut() {
                    let n = self.dec.process(buf, &mut self.dec_buf);
                    if let Some(tx) = link.vad_samples.as_mut() {
                        if let Ok(mut chunk) = tx.write_chunk(n.min(tx.slots())) {
                            let (a, b) = chunk.as_mut_slices();
                            let la = a.len();
                            a.copy_from_slice(&self.dec_buf[..la]);
                            b.copy_from_slice(&self.dec_buf[la..la + b.len()]);
                            chunk.commit_all();
                        }
                    }
                }
                self.last_vad =
                    produced_vad.unwrap_or_else(|| f32::from_bits(prob.load(Ordering::Acquire)));
            }
            VadLink::Sync(v) => {
                let n = self.dec.process(buf, &mut self.dec_buf);
                if let Some(p) = v.push(&self.dec_buf[..n]) {
                    self.last_vad = p;
                }
            }
        }
        self.last_vad
    }
}
