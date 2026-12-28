//! The real-time engine object (owned by the audio thread) and its UI-side [`Controller`].
//!
//! Communication is lock-free: parameters through `ArcSwap` + a generation counter, flags and
//! status through atomics, meters through an SPSC ring, and new neural stages through an SPSC ring
//! of boxes (the replaced stage goes back through a "graveyard" ring so nothing is freed on the
//! audio thread).

use crate::chain::Chain;
use crate::delay::DelayLine;
use crate::meters::MeterFrame;
use crate::ml::{MlMode, MlStage, MlStats};
use crate::params::EngineParams;
use crate::voiceid::{Score, Verdict, VidBlock, VidShared, VoiceId, VoicePolicy, VID_BLOCK};
use arc_swap::ArcSwap;
use resona_ai::{DenoiserKind, HOP};
use resona_dsp::gate::GateState;
use resona_dsp::resample::Decimate3;
use resona_dsp::smooth::{BypassFade, Smoothed};
use resona_dsp::util::{pow_to_db, sanitize};
use resona_dsp::SAMPLE_RATE;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
struct AtomicF32(AtomicU32);
impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
}

/// Calibration phases, published to the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CalibrationPhase {
    Idle = 0,
    Silence = 1,
    Speech = 2,
    Done = 3,
}

const CALIB_BLOCKS: u32 = 300; // quiet step: 3 s
/// Talking step: from the user's first word (the sentence is on screen from the start, so they
/// can read ahead during the quiet step) until they stop — a second of quiet after at least
/// 2.5 s — so the whole sentence is heard however fast they read…
const CALIB_SPEECH_MIN: u32 = 250;
const CALIB_END_QUIET: u32 = 100;
/// …and at most 15 s;
const CALIB_SPEECH_MAX: u32 = 1500;
/// the progress bar assumes about 5 s.
const CALIB_SPEECH_EXPECTED: f32 = 500.0;
/// Waiting up to 15 s for that first word before giving up ("didn't hear you").
const CALIB_SPEECH_WAIT: u32 = 1500;
const CALIB_FIRST_WORD_BLOCKS: u32 = 10;

/// State shared between the audio thread and the controller.
pub struct Shared {
    params: ArcSwap<EngineParams>,
    params_gen: AtomicU64,
    manual_mute: AtomicBool,
    idle: AtomicBool,
    calib_request: AtomicBool,
    calib_phase: AtomicU8,
    calib_floor_db: AtomicF32,
    calib_trim_db: AtomicF32,
    calib_talker_db: AtomicF32,
    calib_skip_speech: AtomicBool,
    /// Progress through the current calibration step, 0..1 (0 while waiting for the first word).
    calib_progress: AtomicF32,
    gate_state: AtomicU8,
    vad: AtomicF32,
    floor_db: AtomicF32,
    cpu_load: AtomicF32,
    block_us_max: AtomicF32,
    latency: AtomicU32,
    blocks: AtomicU64,
    input_rate: AtomicU32,
    input_rate_changed: AtomicBool,
    out_rms_db: AtomicF32,
}

/// The per-stage latency breakdown shown in the UI.
#[derive(Clone, Debug, Serialize, Default)]
pub struct LatencyReport {
    pub denoiser_ms: f32,
    pub pipeline_ms: f32,
    pub gate_lookahead_ms: f32,
    pub limiter_ms: f32,
    pub engine_total_ms: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineStatus {
    pub gate: GateState,
    pub vad: f32,
    pub noise_floor_db: f32,
    pub cpu_load: f32,
    pub block_us_max: f32,
    pub latency_ms: f32,
    pub late_blocks: u64,
    pub blocks: u64,
    pub manual_mute: bool,
    pub idle: bool,
    pub calibration: CalibrationPhase,
    pub calib_floor_db: f32,
    pub calib_suggested_trim_db: f32,
    /// Talker level measured by the speech step (NaN if not enough speech was heard).
    pub calib_talker_db: f32,
    /// Progress through the current calibration step, 0..1.
    pub calib_progress: f32,
    pub ml_decision: String,
    pub denoiser: DenoiserKind,
}

/// Audio-thread side.
pub struct Engine {
    chain: Chain,
    ml: Box<MlStage>,
    shared: Arc<Shared>,
    p: EngineParams,
    gen: u64,
    raw: DelayLine,
    raw_buf: [f32; HOP],
    bypass: BypassFade,
    swap_gain: Smoothed,
    pending_ml: Option<Box<MlStage>>,
    new_ml: rtrb::Consumer<Box<MlStage>>,
    graveyard: rtrb::Producer<Box<MlStage>>,
    meters: rtrb::Producer<MeterFrame>,
    ml_stats: Arc<MlStats>,
    calib_n: u32,
    calib_speech_acc: f64,
    calib_speech_n: u32,
    /// The talking step heard the user's first word and is recording.
    calib_heard: bool,
    /// Quiet step: mean input power (broadband, like `in_rms`), the reference for "first word".
    calib_room_acc: f64,
    /// Consecutive blocks clearly above the room, before the first word counts.
    calib_loud_run: u32,
    /// Consecutive blocks near the room's level after the first word (they've stopped).
    calib_quiet_run: u32,
    was_idle: bool,
    // Voice ID ("only my voice").
    vid: VoiceId,
    vid_shared: Arc<VidShared>,
    vid_policy: VoicePolicy,
    vid_dec: Decimate3,
    vid_block: VidBlock,
    vid_seq: u64,
    vid_scores: [Option<Score>; 4],
    vid_was_enrolling: bool,
}

/// UI side.
pub struct Controller {
    shared: Arc<Shared>,
    new_ml: Arc<Mutex<rtrb::Producer<Box<MlStage>>>>,
    graveyard: Mutex<rtrb::Consumer<Box<MlStage>>>,
    meters: Mutex<Option<rtrb::Consumer<MeterFrame>>>,
    mode: MlMode,
    with_vad: bool,
    current: Mutex<(DenoiserKind, f32)>,
    ml_info: Arc<Mutex<MlInfo>>,
    building: Arc<AtomicBool>,
    vid: Arc<VidShared>,
}

/// What the controller knows about the current neural stage: decision text, stats, kind,
/// latency and pipeline delay (samples).
type MlInfo = (String, Arc<MlStats>, DenoiserKind, usize, usize);

/// Create an engine and its controller. Loads models (blocking, ~1–2 s): call off the audio thread.
pub fn create(
    params: EngineParams,
    mode: MlMode,
    with_vad: bool,
) -> anyhow::Result<(Engine, Controller)> {
    let p = params.sanitized();
    let ml = Box::new(MlStage::build(
        p.denoiser,
        p.atten_limit_db,
        mode,
        with_vad,
    )?);
    let shared = Arc::new(Shared {
        params: ArcSwap::from_pointee(p),
        params_gen: AtomicU64::new(1),
        manual_mute: AtomicBool::new(false),
        idle: AtomicBool::new(false),
        calib_request: AtomicBool::new(false),
        calib_phase: AtomicU8::new(CalibrationPhase::Idle as u8),
        calib_floor_db: AtomicF32::new(f32::NAN),
        calib_trim_db: AtomicF32::new(0.0),
        calib_talker_db: AtomicF32::new(f32::NAN),
        calib_skip_speech: AtomicBool::new(false),
        calib_progress: AtomicF32::new(0.0),
        gate_state: AtomicU8::new(GateState::Muted as u8),
        vad: AtomicF32::new(0.0),
        floor_db: AtomicF32::new(-65.0),
        cpu_load: AtomicF32::new(0.0),
        block_us_max: AtomicF32::new(0.0),
        latency: AtomicU32::new(0),
        blocks: AtomicU64::new(0),
        input_rate: AtomicU32::new(48_000),
        input_rate_changed: AtomicBool::new(false),
        out_rms_db: AtomicF32::new(-120.0),
    });
    let (ml_tx, ml_rx) = rtrb::RingBuffer::new(4);
    let (gy_tx, gy_rx) = rtrb::RingBuffer::new(8);
    let (m_tx, m_rx) = rtrb::RingBuffer::new(256);
    let chain = Chain::new(&p);
    let ml_info = Arc::new(Mutex::new((
        ml.decision().to_string(),
        ml.stats().clone(),
        ml.kind(),
        ml.latency(),
        ml.pipeline_delay(),
    )));
    let ml_stats = ml.stats().clone();
    let vid_shared = Arc::new(VidShared::default());
    // Offline and simulations score in-line (deterministic); live on a background thread.
    let vid = match mode {
        MlMode::Sync | MlMode::Lockstep => VoiceId::sync(),
        _ => VoiceId::spawn(vid_shared.clone()),
    };
    let mut e = Engine {
        chain,
        ml,
        shared: shared.clone(),
        p,
        gen: 1,
        raw: DelayLine::new(8 * HOP, 0),
        raw_buf: [0.0; HOP],
        bypass: BypassFade::new(false, SAMPLE_RATE),
        swap_gain: Smoothed::new(1.0, 3.0, SAMPLE_RATE),
        pending_ml: None,
        new_ml: ml_rx,
        graveyard: gy_tx,
        meters: m_tx,
        ml_stats,
        calib_n: 0,
        calib_speech_acc: 0.0,
        calib_speech_n: 0,
        calib_heard: false,
        calib_room_acc: 0.0,
        calib_loud_run: 0,
        calib_quiet_run: 0,
        was_idle: false,
        vid,
        vid_shared: vid_shared.clone(),
        vid_policy: VoicePolicy::default(),
        vid_dec: Decimate3::new(),
        vid_block: VidBlock {
            seq: 0,
            pcm: [0.0; VID_BLOCK],
            vad: 0.0,
        },
        vid_seq: 0,
        vid_scores: [None; 4],
        vid_was_enrolling: false,
    };
    e.apply_params(p);
    let c = Controller {
        shared,
        new_ml: Arc::new(Mutex::new(ml_tx)),
        graveyard: Mutex::new(gy_rx),
        meters: Mutex::new(Some(m_rx)),
        mode,
        with_vad,
        current: Mutex::new((p.denoiser, p.atten_limit_db)),
        ml_info,
        building: Arc::new(AtomicBool::new(false)),
        vid: vid_shared,
    };
    Ok((e, c))
}

impl Engine {
    fn apply_params(&mut self, p: EngineParams) {
        // Learnt levels follow the input trim, so changing it doesn't mis-arm the gate.
        let dt = p.input_trim_db - self.p.input_trim_db;
        self.chain.gate.shift_levels(dt);
        self.p = p;
        self.chain.apply(&p);
        self.ml
            .set_enabled(p.denoise_enabled && p.denoiser != DenoiserKind::Off);
        self.bypass.set_enabled(p.bypass_all);
        self.update_latency();
    }

    fn update_latency(&mut self) {
        let lat = self.ml.latency() + self.chain.latency();
        self.raw.set_delay(lat);
        self.shared.latency.store(lat as u32, Ordering::Relaxed);
    }

    /// Total in-engine algorithmic latency in samples.
    pub fn latency(&self) -> usize {
        self.ml.latency() + self.chain.latency()
    }

    pub fn latency_report(&self) -> LatencyReport {
        let ms = |n: usize| n as f32 / SAMPLE_RATE * 1e3;
        let pd = self.ml.pipeline_delay();
        LatencyReport {
            denoiser_ms: ms(self.ml.latency() - pd),
            pipeline_ms: ms(pd),
            gate_lookahead_ms: ms(self.chain.gate.latency()),
            limiter_ms: ms(self.chain.limiter.latency()),
            engine_total_ms: ms(self.latency()),
        }
    }

    pub fn gate_state(&self) -> GateState {
        self.chain.gate.state()
    }
    /// The gate's learnt near-end talker level (dBFS, voice band), once known.
    pub fn talker_db(&self) -> Option<f32> {
        self.chain.gate.talker_db()
    }
    /// The newest speech probability from the VAD.
    pub fn vad(&self) -> f32 {
        self.ml.vad()
    }
    /// Openings the gate refused because of an impulsive transient (snap, clap, key click).
    pub fn gate_transient_vetoes(&self) -> u64 {
        self.chain.gate.transient_vetoes
    }
    pub fn gate_openings(&self) -> u64 {
        self.chain.gate.openings
    }
    pub fn ml_decision(&self) -> &str {
        self.ml.decision()
    }
    pub fn late_blocks(&self) -> u64 {
        self.ml_stats.late_blocks.load(Ordering::Relaxed)
    }
    /// Apply parameters synchronously from the owning thread (offline tools and tests). The live
    /// app uses [`Controller::set_params`] instead.
    pub fn set_params_direct(&mut self, p: EngineParams) {
        self.apply_params(p.sanitized());
    }

    pub fn calibrate_floor(&mut self, floor_db: f32) {
        self.chain.gate.floor.calibrate(floor_db);
    }

    /// Per-thread set-up for the audio thread. `arc_swap` registers a small per-thread node the
    /// first time a thread loads from an `ArcSwap`; do that here, before the real-time loop, rather
    /// than on the first parameter change mid-call.
    pub fn prepare_thread(&mut self) {
        drop(self.shared.params.load());
    }

    /// Process one 10 ms block (480 samples at 48 kHz). Real-time safe: no allocation, no locks.
    /// Call [`Engine::prepare_thread`] once on the audio thread first.
    pub fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        debug_assert_eq!(input.len(), HOP);
        debug_assert_eq!(output.len(), HOP);
        let t0 = Instant::now();

        // Parameters.
        let gen = self.shared.params_gen.load(Ordering::Acquire);
        if gen != self.gen {
            self.gen = gen;
            let p = **self.shared.params.load();
            self.apply_params(p);
        }
        if self.shared.input_rate_changed.swap(false, Ordering::AcqRel) {
            self.chain
                .set_input_rate(self.shared.input_rate.load(Ordering::Relaxed));
        }
        self.chain
            .gate
            .set_manual_mute(self.shared.manual_mute.load(Ordering::Relaxed));

        // Neural stage swap with a short fade-out / fade-in.
        if self.pending_ml.is_none() {
            if let Ok(m) = self.new_ml.pop() {
                self.pending_ml = Some(m);
                self.swap_gain.set(0.0);
            }
        }
        if self.pending_ml.is_some() && self.swap_gain.value() < 1e-3 {
            let mut m = self.pending_ml.take().unwrap();
            std::mem::swap(&mut self.ml, &mut m);
            self.ml_stats = self.ml.stats().clone_ref();
            if let Err(old) = self.graveyard.push(m) {
                // Graveyard full (controller not draining): never free on the audio thread.
                std::mem::forget(old);
            }
            let p = self.p;
            self.apply_params(p);
            self.swap_gain.set(1.0);
        }

        // Idle (no app listening): pass silence, skip the AI entirely.
        if self.shared.idle.load(Ordering::Relaxed) {
            output.fill(0.0);
            self.was_idle = true;
            self.shared
                .gate_state
                .store(GateState::Muted as u8, Ordering::Relaxed);
            self.shared.cpu_load.set(0.0);
            return;
        }
        if self.was_idle {
            self.was_idle = false;
            self.swap_gain.reset(0.0);
            self.swap_gain.set(1.0);
        }

        output.copy_from_slice(input);
        sanitize(output);
        self.raw.process(output, &mut self.raw_buf);

        let in_level = self.chain.process_pre(output);
        // The attenuation limit applies only while the gate lets speech through: a little room
        // under the voice keeps it natural, and between words the denoiser removes everything
        // and the gate outputs exact silence. With the gate off it always applies.
        let lim = if !self.p.gate.enabled || self.chain.gate.deciding_open() {
            self.p.atten_limit_db
        } else {
            100.0
        };
        self.ml.set_attenuation_limit_db(lim);
        let vad = self.ml.process(output);
        let denoised_rms = resona_dsp::util::rms(output);
        self.voice_id_step(output, vad);
        self.calibration_step(in_level.rms);
        self.chain.process_post(output, vad);

        if !self.bypass.fully_bypassed() {
            // bypass "enabled" means A/B → raw
            self.bypass.mix(output, &mut self.raw_buf);
            output.copy_from_slice(&self.raw_buf);
        } else {
            self.bypass.advance(HOP);
        }
        if !self.swap_gain.is_settled() || self.swap_gain.value() != 1.0 {
            for x in output.iter_mut() {
                *x *= self.swap_gain.next();
            }
        }
        sanitize(output);
        // Last line of defence for the device (the limiter already holds -1 dBTP; A/B raw may not).
        for x in output.iter_mut() {
            *x = x.clamp(-1.0, 1.0);
        }

        // Publish.
        let out_level = resona_dsp::meter::Level::measure(output);
        let state = self.chain.gate.state();
        let frame = MeterFrame {
            in_peak: in_level.peak,
            in_rms: in_level.rms,
            out_peak: out_level.peak,
            out_rms: out_level.rms,
            comp_gr_db: self.chain.comp_gr_db(),
            limiter_gr_db: self.chain.limiter_gr_db(),
            deesser_gr_db: self.chain.deesser_gr_db(),
            gate_gain: self.chain.gate.gain(),
            gate_state: if self.p.bypass_all {
                GateState::Bypassed as u8
            } else {
                state as u8
            },
            vad,
            noise_floor_db: self.chain.gate.floor.floor_db(),
            leveler_db: self.chain.leveler.gain_db(),
            denoised_rms,
        };
        let _ = self.meters.push(frame);
        self.shared
            .gate_state
            .store(frame.gate_state, Ordering::Relaxed);
        self.shared.vad.set(vad);
        self.shared.floor_db.set(frame.noise_floor_db);
        self.shared
            .out_rms_db
            .set(resona_dsp::lin_to_db(out_level.rms));
        self.shared.blocks.fetch_add(1, Ordering::Relaxed);
        let us = t0.elapsed().as_secs_f32() * 1e6;
        let load = us / 10_000.0;
        self.shared
            .cpu_load
            .set(0.95 * self.shared.cpu_load.get() + 0.05 * load);
        if us > self.shared.block_us_max.get() {
            self.shared.block_us_max.set(us);
        }
    }

    /// Voice ID: hand the denoised block to the scorer, turn scores into a verdict, and keep the
    /// gate shut for voices that aren't the user's.
    fn voice_id_step(&mut self, denoised: &[f32], vad: f32) {
        self.vid_seq += 1;
        let on = self.p.voice_id && self.vid_shared.active.load(Ordering::Relaxed);
        let enrolling = self.vid_shared.enrolling.load(Ordering::Relaxed);
        // One more block after enrolment ends, so the scorer sees it end and learns.
        let ending = std::mem::replace(&mut self.vid_was_enrolling, enrolling) && !enrolling;
        if on || enrolling || ending {
            self.vid_dec.process(denoised, &mut self.vid_block.pcm);
            self.vid_block.seq = self.vid_seq;
            self.vid_block.vad = vad;
            self.vid
                .exchange(&self.vid_block, &self.vid_shared, &mut self.vid_scores);
            let th = self.vid_shared.thresholds();
            for s in self.vid_scores.iter().flatten() {
                self.vid_policy.on_score(self.vid_seq, *s, th);
            }
        } else {
            self.vid_policy.reset();
        }
        let verdict = if on {
            self.vid_policy.verdict(self.vid_seq)
        } else {
            Verdict::Unknown
        };
        self.chain.gate.set_voice_veto(verdict == Verdict::Other);
        self.vid_shared.verdict.store(
            match verdict {
                Verdict::Unknown => 0,
                Verdict::Me => 1,
                Verdict::Other => 2,
            },
            Ordering::Relaxed,
        );
    }

    /// Openings the gate refused or cut short because the voice wasn't the user's.
    pub fn gate_voice_vetoes(&self) -> u64 {
        self.chain.gate.voice_vetoes
    }

    /// Voice ID state (offline tools: set a voiceprint, enrol).
    pub fn voice_id(&self) -> &Arc<VidShared> {
        &self.vid_shared
    }

    fn calibration_step(&mut self, in_rms: f32) {
        if self.shared.calib_request.swap(false, Ordering::AcqRel) {
            self.calib_n = 0;
            self.calib_speech_acc = 0.0;
            self.calib_speech_n = 0;
            self.calib_heard = false;
            self.calib_room_acc = 0.0;
            self.calib_loud_run = 0;
            self.calib_quiet_run = 0;
            self.vid_shared.enrolling.store(false, Ordering::Release);
            self.shared.calib_progress.set(0.0);
            self.shared
                .calib_phase
                .store(CalibrationPhase::Silence as u8, Ordering::Release);
        }
        match self.shared.calib_phase.load(Ordering::Acquire) {
            1 => {
                if self.calib_n == 0 {
                    self.chain.gate.begin_calibration();
                }
                self.calib_n += 1;
                self.calib_room_acc += (in_rms as f64).powi(2);
                self.shared
                    .calib_progress
                    .set(self.calib_n as f32 / CALIB_BLOCKS as f32);
                if self.calib_n >= CALIB_BLOCKS {
                    self.chain.gate.finish_calibration();
                    self.shared.calib_progress.set(0.0);
                    self.shared
                        .calib_floor_db
                        .set(self.chain.gate.floor.floor_db());
                    self.calib_n = 0;
                    let next = if self.shared.calib_skip_speech.load(Ordering::Relaxed) {
                        CalibrationPhase::Done
                    } else {
                        CalibrationPhase::Speech
                    };
                    self.shared.calib_phase.store(next as u8, Ordering::Release);
                }
            }
            2 => {
                let db = resona_dsp::lin_to_db(in_rms);
                let loud = db > self.shared.calib_floor_db.get() + 10.0;
                self.calib_n += 1;
                if !self.calib_heard {
                    // First word: 100 ms clearly (12 dB) above the room as measured in the quiet
                    // step, on the same broadband level, so hiss and clicks don't count.
                    let room_db = pow_to_db((self.calib_room_acc / CALIB_BLOCKS as f64) as f32);
                    if db > room_db + 12.0 {
                        self.calib_loud_run += 1;
                    } else {
                        self.calib_loud_run = 0;
                    }
                    if self.calib_loud_run >= CALIB_FIRST_WORD_BLOCKS {
                        // First word: record the next 4 s (the gate keeps its own frames).
                        self.calib_heard = true;
                        self.calib_n = 1;
                        self.chain.gate.begin_calibration();
                        // Learn the voice from the sentence too.
                        if self.vid_shared.learn_on_calibration.load(Ordering::Relaxed) {
                            self.vid_shared.enrolling.store(true, Ordering::Release);
                        }
                    } else if self.calib_n >= CALIB_SPEECH_WAIT {
                        // Nobody spoke: keep the room measurement, suggest nothing for the voice.
                        self.shared.calib_trim_db.set(0.0);
                        self.shared.calib_talker_db.set(f32::NAN);
                        self.shared.calib_progress.set(0.0);
                        self.shared
                            .calib_phase
                            .store(CalibrationPhase::Done as u8, Ordering::Release);
                        return;
                    } else {
                        return;
                    }
                }
                // Average input level of the louder (speech) blocks → suggested trim toward -20 dBFS.
                if loud {
                    self.calib_speech_acc += (in_rms as f64).powi(2);
                    self.calib_speech_n += 1;
                }
                // Done when they've stopped: a second near the room's level after 2.5 s.
                let room_db = pow_to_db((self.calib_room_acc / CALIB_BLOCKS as f64) as f32);
                if db < room_db + 6.0 {
                    self.calib_quiet_run += 1;
                } else {
                    self.calib_quiet_run = 0;
                }
                let stopped =
                    self.calib_n >= CALIB_SPEECH_MIN && self.calib_quiet_run >= CALIB_END_QUIET;
                self.shared
                    .calib_progress
                    .set((self.calib_n as f32 / CALIB_SPEECH_EXPECTED).min(0.95));
                if stopped || self.calib_n >= CALIB_SPEECH_MAX {
                    let trim = if self.calib_speech_n > 20 {
                        let rms_db =
                            pow_to_db((self.calib_speech_acc / self.calib_speech_n as f64) as f32);
                        (-20.0 - rms_db).clamp(-12.0, 12.0)
                    } else {
                        0.0
                    };
                    self.shared.calib_trim_db.set(trim);
                    let talker = self.chain.gate.finish_talker_calibration();
                    self.shared.calib_talker_db.set(talker.unwrap_or(f32::NAN));
                    self.shared.calib_progress.set(1.0);
                    self.vid_shared.enrolling.store(false, Ordering::Release);
                    self.shared
                        .calib_phase
                        .store(CalibrationPhase::Done as u8, Ordering::Release);
                }
            }
            _ => {}
        }
    }
}

trait CloneRef {
    fn clone_ref(&self) -> Self;
}
impl CloneRef for Arc<MlStats> {
    /// Arc clone = atomic increment; never allocates.
    fn clone_ref(&self) -> Self {
        Arc::clone(self)
    }
}

impl Controller {
    /// Voice ID state: model, verdict, enrolment results.
    pub fn voice_id(&self) -> &Arc<VidShared> {
        &self.vid
    }

    /// Use this voiceprint (the user's voice on the current mic), or none.
    pub fn set_voiceprint(&self, p: Option<crate::voiceid::Voiceprint>) {
        let has = p.is_some();
        self.vid.set_print(p);
        self.vid.active.store(has, Ordering::Release);
    }

    /// Learn the voice from what the mic hears until this is turned off (calibration does this
    /// by itself during its talking step).
    pub fn set_voice_enrolling(&self, on: bool) {
        self.vid.enrolling.store(on, Ordering::Release);
    }

    pub fn params(&self) -> EngineParams {
        **self.shared.params.load()
    }

    /// Apply new parameters (smoothed by the engine). Rebuilds the neural stage in the background
    /// when the denoiser changes.
    pub fn set_params(&self, p: EngineParams) {
        let p = p.sanitized();
        self.shared.params.store(Arc::new(p));
        self.shared.params_gen.fetch_add(1, Ordering::AcqRel);
        let mut cur = self.current.lock().unwrap();
        // The attenuation limit travels with each block, so only a new denoiser needs a rebuild.
        let kind_changed = cur.0 != p.denoiser;
        if kind_changed {
            *cur = (p.denoiser, p.atten_limit_db);
            drop(cur);
            self.rebuild_ml(p.denoiser, p.atten_limit_db);
        } else {
            cur.1 = p.atten_limit_db;
        }
    }

    fn rebuild_ml(&self, kind: DenoiserKind, atten: f32) {
        let tx = self.new_ml.clone();
        let mode = self.mode;
        let with_vad = self.with_vad;
        let info = self.ml_info.clone();
        let building = self.building.clone();
        building.store(true, Ordering::Release);
        let job = move || {
            match MlStage::build(kind, atten, mode, with_vad) {
                Ok(m) => {
                    *info.lock().unwrap() = (
                        m.decision().to_string(),
                        m.stats().clone(),
                        m.kind(),
                        m.latency(),
                        m.pipeline_delay(),
                    );
                    let _ = tx.lock().unwrap().push(Box::new(m));
                }
                Err(e) => log::error!("failed to build {kind:?}: {e:#}"),
            }
            building.store(false, Ordering::Release);
        };
        if matches!(mode, MlMode::Sync | MlMode::Lockstep) {
            job();
        } else {
            std::thread::Builder::new()
                .name("resona-ml-build".into())
                .spawn(job)
                .expect("spawn");
        }
    }

    /// True while a new neural stage is being loaded.
    pub fn is_rebuilding(&self) -> bool {
        self.building.load(Ordering::Acquire)
    }

    pub fn set_manual_mute(&self, m: bool) {
        self.shared.manual_mute.store(m, Ordering::Relaxed);
    }
    pub fn toggle_mute(&self) -> bool {
        let m = !self.shared.manual_mute.load(Ordering::Relaxed);
        self.set_manual_mute(m);
        m
    }
    pub fn manual_mute(&self) -> bool {
        self.shared.manual_mute.load(Ordering::Relaxed)
    }
    pub fn set_idle(&self, idle: bool) {
        self.shared.idle.store(idle, Ordering::Relaxed);
    }
    pub fn set_input_rate(&self, rate: u32) {
        self.shared.input_rate.store(rate, Ordering::Relaxed);
        self.shared
            .input_rate_changed
            .store(true, Ordering::Release);
    }
    /// Start the guided calibration: 3 s of silence, then (unless `skip_speech`) 4 s of speech
    /// from the user's first word (waiting up to 15 s for it).
    pub fn start_calibration(&self, skip_speech: bool) {
        self.shared
            .calib_skip_speech
            .store(skip_speech, Ordering::Relaxed);
        self.shared.calib_request.store(true, Ordering::Release);
    }
    /// A calibration was requested and the audio thread hasn't started it yet.
    pub fn calibration_pending(&self) -> bool {
        self.shared.calib_request.load(Ordering::Acquire)
    }
    /// Take the meter stream (once).
    pub fn take_meters(&self) -> Option<rtrb::Consumer<MeterFrame>> {
        self.meters.lock().unwrap().take()
    }
    /// Free replaced neural stages. Call periodically from a non-audio thread.
    pub fn housekeeping(&self) {
        let mut g = self.graveyard.lock().unwrap();
        while let Ok(old) = g.pop() {
            drop(old);
        }
    }
    pub fn status(&self) -> EngineStatus {
        let sh = &self.shared;
        let info = self.ml_info.lock().unwrap();
        EngineStatus {
            gate: GateState::from_u8(sh.gate_state.load(Ordering::Relaxed)),
            vad: sh.vad.get(),
            noise_floor_db: sh.floor_db.get(),
            cpu_load: sh.cpu_load.get(),
            block_us_max: sh.block_us_max.get(),
            latency_ms: sh.latency.load(Ordering::Relaxed) as f32 / SAMPLE_RATE * 1e3,
            late_blocks: info.1.late_blocks.load(Ordering::Relaxed),
            blocks: sh.blocks.load(Ordering::Relaxed),
            manual_mute: sh.manual_mute.load(Ordering::Relaxed),
            idle: sh.idle.load(Ordering::Relaxed),
            calibration: match sh.calib_phase.load(Ordering::Relaxed) {
                1 => CalibrationPhase::Silence,
                2 => CalibrationPhase::Speech,
                3 => CalibrationPhase::Done,
                _ => CalibrationPhase::Idle,
            },
            calib_floor_db: sh.calib_floor_db.get(),
            calib_progress: sh.calib_progress.get(),
            calib_suggested_trim_db: sh.calib_trim_db.get(),
            calib_talker_db: sh.calib_talker_db.get(),
            ml_decision: info.0.clone(),
            denoiser: info.2,
        }
    }
    /// Latency breakdown (from the most recently built neural stage).
    pub fn latency_report(&self) -> LatencyReport {
        let p = self.params();
        let info = self.ml_info.lock().unwrap();
        let ms = |n: f32| n / SAMPLE_RATE * 1e3;
        let gate = (p.gate.clamped().lookahead_ms * 1e-3 * SAMPLE_RATE).round();
        let lim = resona_dsp::limiter::Limiter::new(-1.0, 1.5, 50.0, SAMPLE_RATE).latency() as f32;
        let den = (info.3 - info.4) as f32;
        let pipe = info.4 as f32;
        LatencyReport {
            denoiser_ms: ms(den),
            pipeline_ms: ms(pipe),
            gate_lookahead_ms: ms(gate),
            limiter_ms: ms(lim),
            engine_total_ms: ms(den + pipe + gate + lim),
        }
    }
}
