//! The voice gate ("auto-mute"): the voice-activity detector decides, the output is exactly zero
//! whenever the user isn't talking.
//!
//! Two timelines (docs/DECISIONS.md, "Voice-only gate (1.3)"):
//!
//! * **Analysis** ([`Gate::analyze`]) runs on the undelayed, denoised signal. Opening needs
//!   `confirm_ms` of continuous Silero probability ≥ `vad_open` *and* a level near the talker's
//!   (energy can only veto, never open), *and* a voiced pitch in at least half of the last 80 ms,
//!   *and* no impulsive transient (snap, clap, key click: a fast rise that has decayed by 25 dB
//!   40 ms later) in the last 120 ms. The opening is back-dated to the estimated onset minus a
//!   30 ms pre-roll; closing happens `hold_ms` after the last frame with probability ≥ `vad_stay`.
//! * **Output** ([`Gate::delay`] then, after every other stage, [`Gate::apply`]): the audio runs
//!   `lookahead_ms` behind the analysis, so the decision is known before the audio it governs
//!   leaves. The gain follows raised-cosine fades (`attack_ms` in, `release_ms` out) and is the
//!   last multiply of the chain, so nothing after it can lift residual noise: closed means every
//!   sample is exactly `0.0`.

use crate::biquad::{Biquad, Coefs};
use crate::noise_floor::{percentile90, NoiseFloor, FRAME_MS};
use crate::resample::Decimate3;
use crate::util::{pow_to_db, tc_coef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum GateState {
    Open = 0,
    Hold = 1,
    /// Kept for older settings and UIs; the gate no longer ducks (closed is muted).
    Ducked = 2,
    Muted = 3,
    ManualMute = 4,
    Bypassed = 5,
}

impl GateState {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Open,
            1 => Self::Hold,
            2 => Self::Ducked,
            3 => Self::Muted,
            4 => Self::ManualMute,
            _ => Self::Bypassed,
        }
    }
    /// True if speech is being transmitted.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::Hold | Self::Bypassed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GateParams {
    pub enabled: bool,
    /// The level (voice band) must be this far above the learnt noise floor to open.
    pub open_margin_db: f32,
    /// Silero probability that counts toward opening.
    pub vad_open: f32,
    /// Silero probability that keeps the gate open (hysteresis).
    pub vad_stay: f32,
    /// Continuous speech evidence needed before opening (ms).
    pub confirm_ms: f32,
    /// How far the audio runs behind the decision (ms): room to back-date the opening.
    pub lookahead_ms: f32,
    /// Fade-in (ms, raised cosine).
    pub attack_ms: f32,
    /// Stay open this long after the last speech (ms).
    pub hold_ms: f32,
    /// Fade-out (ms, raised cosine).
    pub release_ms: f32,
    /// Background-voice rejection: once the user's level is known, sound more than this far below
    /// it doesn't open the gate. 0 disables.
    pub talker_rel_db: f32,
    /// Refuse to open on impulsive, unvoiced sounds (snaps, claps, key clicks).
    pub reject_transients: bool,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            enabled: true,
            open_margin_db: 12.0,
            vad_open: 0.6,
            vad_stay: 0.35,
            confirm_ms: 70.0,
            lookahead_ms: DEFAULT_LOOKAHEAD_MS,
            attack_ms: 8.0,
            hold_ms: 250.0,
            release_ms: 60.0,
            talker_rel_db: TALKER_REL_DB,
            reject_transients: true,
        }
    }
}

impl GateParams {
    pub fn clamped(mut self) -> Self {
        let c = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = Self::default();
        self.open_margin_db = c(self.open_margin_db, 3.0, 30.0, d.open_margin_db);
        self.vad_open = c(self.vad_open, 0.05, 0.99, d.vad_open);
        self.vad_stay = c(self.vad_stay, 0.01, self.vad_open, d.vad_stay);
        self.confirm_ms = c(self.confirm_ms, 20.0, 200.0, d.confirm_ms);
        self.lookahead_ms = c(
            self.lookahead_ms,
            MIN_LOOKAHEAD_MS,
            MAX_LOOKAHEAD_MS,
            d.lookahead_ms,
        );
        self.attack_ms = c(self.attack_ms, 1.0, 30.0, d.attack_ms);
        self.hold_ms = c(self.hold_ms, 50.0, 1500.0, d.hold_ms);
        self.release_ms = c(self.release_ms, 10.0, 500.0, d.release_ms);
        self.talker_rel_db = if !self.talker_rel_db.is_finite() || self.talker_rel_db <= 0.0 {
            0.0
        } else {
            self.talker_rel_db.clamp(12.0, 40.0)
        };
        self
    }
}

pub const DEFAULT_LOOKAHEAD_MS: f32 = 200.0;
pub const MIN_LOOKAHEAD_MS: f32 = 80.0;
pub const MAX_LOOKAHEAD_MS: f32 = 300.0;
/// Detector frames recorded by the Calibrate flow (4 s of 5 ms frames, the longest step).
pub const CALIB_FRAMES: usize = 800;
/// Default background-voice rejection. Once the near-end talker's level is known, sound below
/// `talker − talker_rel_db` doesn't open the gate: distant voices (café babble, a colleague across
/// the room) are speech too, but much quieter than the person at the mic.
pub const TALKER_REL_DB: f32 = 26.0;
/// Talker level tracker time constant (confirmed speech only).
const TALKER_TAU_MS: f32 = 3000.0;
/// Frames more than this below the talker estimate don't update it.
const TALKER_LEARN_WINDOW_DB: f32 = 12.0;
/// Confirmed speech frames needed before the talker level is used (200 ms).
const TALKER_MIN_FRAMES: u32 = 40;
/// Silero answers for the 32 ms window that ended at the block it arrives with.
const VAD_WINDOW_MS: f32 = 32.0;
/// Probability that marks the start of an utterance (for back-dating).
const P_ONSET: f32 = 0.3;
/// Audio kept before the estimated onset.
/// Level above the floor (dB) that marks where a word started, for back-dating the opening.
const ONSET_MARGIN_DB: f32 = 6.0;
/// Longest level dip (ms) that pauses rather than resets the evidence for opening.
const LEVEL_GAP_MS: f32 = 50.0;
const PREROLL_MS: f32 = 30.0;
/// Once open, stay open at least this long.
const MIN_OPEN_MS: f32 = 200.0;
// Transient rejection.
const SUB_MS: f32 = 1.0;
const ONSET_RISE_DB: f32 = 18.0;
const IMPULSE_DECAY_DB: f32 = 25.0;
const IMPULSE_CHECK_MS: f32 = 40.0;
const TRANSIENT_VETO_MS: f32 = 120.0;
// Voicing: normalised autocorrelation on 16 kHz audio, F0 70–400 Hz, 40 ms window.
const V_WIN: usize = 640;
const V_LAG_MIN: usize = 40;
const V_LAG_MAX: usize = 229;
const V_RING: usize = 1024;
const NACF_VOICED: f32 = 0.45;
/// At least this many of the last 8 (10 ms) frames must be voiced to open. Two, not four: a word
/// that starts breathy or with a fricative reached four only after the look-ahead was used
/// up (eval: office 20 dB, sentence at 44.7 s, clipped by 17 dB). Snaps, claps and clicks have no
/// pitch at all, so they still fail.
const VOICED_MIN: u32 = 2;
const BLOCK_HIST: usize = 64;
const EVENTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Closed,
    Open,
    Hold,
}

#[derive(Clone, Debug)]
pub struct Gate {
    fs: f32,
    p: GateParams,
    pub floor: NoiseFloor,
    // Main delay line (the output runs `delay_len` samples behind the analysis).
    delay: Vec<f32>,
    dpos: usize,
    delay_len: usize,
    // 5 ms detector frames on the voice band (floor, talker level, calibration).
    det_hp: Biquad,
    det_lp: Biquad,
    calib: [f32; CALIB_FRAMES],
    calib_n: usize,
    calibrating: bool,
    frame_len: usize,
    frame_acc: f32,
    frame_n: usize,
    blk_acc: f32,
    blk_n: usize,
    talker_db: f32,
    talker_frames: u32,
    // Transients (1 ms broadband sub-blocks).
    sub_len: usize,
    sub_acc: f32,
    sub_n: usize,
    sub_mean: f32,
    sub_recent: [f32; 10],
    sub_ri: usize,
    pending: Option<(u64, f32)>,
    veto_until: u64,
    // Voicing.
    dec: Decimate3,
    dec_buf: [f32; 160],
    vring: [f32; V_RING],
    vpos: usize,
    vframe: [f32; V_WIN],
    voiced_hist: u8,
    // Decision (analysis timeline, absolute sample indices).
    pos: u64,
    vad_prob: f32,
    evidence_ms: f32,
    p_run_start: Option<u64>,
    level_run_start: Option<u64>,
    level_gap_ms: f32,
    decision: Decision,
    hold_until: u64,
    open_since: u64,
    // Output: queued transitions (analysis index, open) and the fade.
    events: [(u64, bool); EVENTS],
    ev_head: usize,
    ev_len: usize,
    out_latency: usize,
    target: bool,
    phase: f32,
    in_step: f32,
    out_step: f32,
    gain: f32,
    // Per analysis block: decision and VAD, read back `delay` later for the output-side state.
    hist: [(Decision, f32); BLOCK_HIST],
    hist_n: u64,
    manual_mute: bool,
    /// "Not the user's voice" (voice ID): no opening, and an open gate closes at once.
    voice_veto: bool,
    /// Openings refused or cut short because the voice wasn't the user's.
    pub voice_vetoes: u64,
    manual_gain: f32,
    manual_coef: f32,
    /// Closed → open transitions (for chatter metrics).
    pub openings: u64,
    /// Openings refused because of an impulsive transient.
    pub transient_vetoes: u64,
}

impl Gate {
    pub fn new(p: GateParams, fs: f32) -> Self {
        let max_delay = (MAX_LOOKAHEAD_MS * 1e-3 * fs) as usize + 1;
        let mut g = Self {
            fs,
            p,
            floor: NoiseFloor::new(-65.0, 1.0),
            delay: vec![0.0; max_delay + 1],
            dpos: 0,
            delay_len: 0,
            det_hp: Biquad::new(Coefs::highpass(250.0, 0.707, fs)),
            det_lp: Biquad::new(Coefs::lowpass(4000.0, 0.707, fs)),
            calib: [0.0; CALIB_FRAMES],
            calib_n: 0,
            calibrating: false,
            frame_len: (FRAME_MS * 1e-3 * fs) as usize,
            frame_acc: 0.0,
            frame_n: 0,
            blk_acc: 0.0,
            blk_n: 0,
            talker_db: -120.0,
            talker_frames: 0,
            sub_len: (SUB_MS * 1e-3 * fs) as usize,
            sub_acc: 0.0,
            sub_n: 0,
            sub_mean: 1e-12,
            sub_recent: [1e-12; 10],
            sub_ri: 0,
            pending: None,
            veto_until: 0,
            dec: Decimate3::new(),
            dec_buf: [0.0; 160],
            vring: [0.0; V_RING],
            vpos: 0,
            vframe: [0.0; V_WIN],
            voiced_hist: 0,
            pos: 0,
            vad_prob: 0.0,
            evidence_ms: 0.0,
            p_run_start: None,
            level_run_start: None,
            level_gap_ms: 0.0,
            decision: Decision::Closed,
            hold_until: 0,
            open_since: 0,
            events: [(0, false); EVENTS],
            ev_head: 0,
            ev_len: 0,
            out_latency: 0,
            target: false,
            phase: 0.0,
            in_step: 0.0,
            out_step: 0.0,
            gain: 0.0,
            hist: [(Decision::Closed, 0.0); BLOCK_HIST],
            hist_n: 0,
            manual_mute: false,
            voice_veto: false,
            voice_vetoes: 0,
            manual_gain: 1.0,
            manual_coef: tc_coef(10e-3 / 3.0, fs),
            openings: 0,
            transient_vetoes: 0,
        };
        g.set_params(p);
        g
    }

    fn ms(&self, ms: f32) -> u64 {
        (ms * 1e-3 * self.fs).round().max(0.0) as u64
    }

    pub fn params(&self) -> GateParams {
        self.p
    }

    pub fn set_params(&mut self, p: GateParams) {
        let p = p.clamped();
        self.p = p;
        self.delay_len = (p.lookahead_ms * 1e-3 * self.fs).round() as usize;
        self.in_step = 1.0 / (p.attack_ms * 1e-3 * self.fs);
        self.out_step = 1.0 / (p.release_ms * 1e-3 * self.fs);
    }

    /// Extra latency between [`delay`](Self::delay) and [`apply`](Self::apply) (e.g. a limiter's
    /// look-ahead), so the gain lines up with the audio it governs.
    pub fn set_output_latency(&mut self, samples: usize) {
        self.out_latency = samples;
    }

    /// Look-ahead latency in samples (the main delay line).
    pub fn latency(&self) -> usize {
        self.delay_len
    }

    pub fn set_manual_mute(&mut self, m: bool) {
        self.manual_mute = m;
    }
    pub fn manual_mute(&self) -> bool {
        self.manual_mute
    }
    /// Voice ID says the voice now being analysed isn't the user's: the gate won't open, and an
    /// open gate closes, back-dated to the oldest audio still in the look-ahead (it belongs to
    /// the same voice), so an opening that hasn't played yet is cancelled.
    pub fn set_voice_veto(&mut self, veto: bool) {
        self.voice_veto = veto;
    }
    /// Latest VAD speech probability (0..1), for the block passed to the next
    /// [`analyze`](Self::analyze).
    pub fn set_vad(&mut self, prob: f32) {
        self.vad_prob = if prob.is_finite() {
            prob.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// The decision and VAD for the audio now leaving the gate (one look-ahead after analysis).
    fn delayed(&self) -> (Decision, f32) {
        let blocks = (self.delay_len / 480) as u64;
        if self.hist_n == 0 || blocks >= self.hist_n {
            return (Decision::Closed, 0.0);
        }
        let i = (self.hist_n - 1 - blocks) as usize % BLOCK_HIST;
        self.hist[i]
    }

    /// The newest decision (the look-ahead side, ahead of what is heard): speech is coming
    /// through now. The engine relaxes the denoiser only while this holds.
    pub fn deciding_open(&self) -> bool {
        self.decision == Decision::Open
    }

    /// The state of what is being heard now.
    pub fn state(&self) -> GateState {
        if self.manual_mute {
            GateState::ManualMute
        } else if !self.p.enabled {
            GateState::Bypassed
        } else if self.phase > 0.0 {
            // Closed while still fading out reads as Hold.
            if self.delayed().0 == Decision::Open {
                GateState::Open
            } else {
                GateState::Hold
            }
        } else {
            GateState::Muted
        }
    }

    /// True while the gate is fully open on confirmed speech (the leveler learns only then).
    pub fn speech_at_output(&self) -> bool {
        self.phase >= 1.0 && self.delayed().1 >= self.p.vad_open
    }

    /// Current output gain (0..1), manual mute included.
    pub fn gain(&self) -> f32 {
        self.gain * self.manual_gain
    }

    /// Learnt level of the near-end talker (voice-band 5 ms frames, dBFS), once known.
    pub fn talker_db(&self) -> Option<f32> {
        (self.talker_frames >= TALKER_MIN_FRAMES).then_some(self.talker_db)
    }

    /// Start recording detector frames for calibration.
    pub fn begin_calibration(&mut self) {
        self.calibrating = true;
        self.calib_n = 0;
    }

    /// Finish calibration: the floor becomes the 90th percentile of the recorded frames.
    /// Returns the new floor (dBFS).
    pub fn finish_calibration(&mut self) -> f32 {
        self.calibrating = false;
        if self.calib_n > 0 {
            let f = percentile90(&mut self.calib[..self.calib_n]);
            self.floor.calibrate(f);
        }
        self.floor.floor_db()
    }

    /// Finish the speech step of calibration: the talker level becomes the mean (dB) of the
    /// recorded frames that are clearly above the noise. Returns it, if enough speech was heard.
    pub fn finish_talker_calibration(&mut self) -> Option<f32> {
        self.calibrating = false;
        let frames = &self.calib[..self.calib_n];
        let mean_above = |lo: f32| {
            let (mut sum, mut n) = (0.0f32, 0u32);
            for &f in frames {
                if f > lo {
                    sum += f;
                    n += 1;
                }
            }
            (if n > 0 { sum / n as f32 } else { f32::NAN }, n)
        };
        let (mut est, mut n) = mean_above(self.floor.floor_db() + self.p.open_margin_db + 6.0);
        for _ in 0..3 {
            if n < TALKER_MIN_FRAMES {
                break;
            }
            (est, n) = mean_above(est - TALKER_LEARN_WINDOW_DB);
        }
        if n >= TALKER_MIN_FRAMES {
            self.set_talker_db(est);
            Some(self.talker_db)
        } else {
            None
        }
    }

    /// Set the near-end talker level directly (from Calibrate, or restored from settings).
    pub fn set_talker_db(&mut self, db: f32) {
        if db.is_finite() {
            self.talker_db = db.clamp(-100.0, 0.0);
            self.talker_frames = self.talker_frames.max(TALKER_MIN_FRAMES);
        }
    }

    /// Shift the learnt levels (noise floor and talker) when the input trim changes by `delta_db`.
    pub fn shift_levels(&mut self, delta_db: f32) {
        if delta_db.is_finite() && delta_db != 0.0 {
            self.floor.calibrate(self.floor.floor_db() + delta_db);
            self.talker_db += delta_db;
        }
    }

    fn talker_known(&self) -> bool {
        self.talker_frames >= TALKER_MIN_FRAMES && self.p.talker_rel_db > 0.0
    }

    /// The level a frame must reach to count as the user (voice band, dBFS).
    /// The block is loud enough to be the calibrated talker (always true before calibration).
    fn near_talker(&self, db: f32) -> bool {
        !self.talker_known() || db > self.talker_db - self.p.talker_rel_db
    }

    fn open_threshold_db(&self) -> f32 {
        let thr = self.floor.floor_db() + self.p.open_margin_db;
        if self.talker_known() {
            thr.max(self.talker_db - self.p.talker_rel_db)
        } else {
            thr
        }
    }

    fn on_frame(&mut self, frame_db: f32) {
        if self.calibrating && self.calib_n < CALIB_FRAMES {
            self.calib[self.calib_n] = frame_db;
            self.calib_n += 1;
        }
        let thr = self.floor.floor_db() + self.p.open_margin_db;
        // Learn the talker's level from confirmed speech near the current estimate (louder
        // background voices and laughter don't drag it down).
        let near_talker = self.talker_frames < TALKER_MIN_FRAMES
            || frame_db > self.talker_db - TALKER_LEARN_WINDOW_DB;
        if self.decision == Decision::Open
            && self.vad_prob >= self.p.vad_open
            && near_talker
            && frame_db > thr + 6.0
        {
            let a = if self.talker_frames < TALKER_MIN_FRAMES {
                1.0 / (self.talker_frames + 1) as f32
            } else {
                FRAME_MS / TALKER_TAU_MS
            };
            self.talker_db += a * (frame_db - self.talker_db);
            self.talker_frames = self.talker_frames.saturating_add(1);
        }
        // Learn the noise level only from frames the VAD considers non-speech.
        self.floor
            .push_frame(frame_db, self.vad_prob >= self.p.vad_stay);
    }

    /// One 1 ms broadband sub-block: impulsive-transient detection. `t` = its end index.
    fn on_sub(&mut self, p: f32, t: u64) {
        let db = pow_to_db(p);
        self.sub_recent[self.sub_ri] = p;
        self.sub_ri = (self.sub_ri + 1) % self.sub_recent.len();
        if let Some((t0, peak)) = self.pending {
            if t.saturating_sub(t0) <= self.ms(5.0) {
                self.pending = Some((t0, peak.max(db)));
            } else if t.saturating_sub(t0) >= self.ms(IMPULSE_CHECK_MS) {
                let recent = self.sub_recent.iter().sum::<f32>() / self.sub_recent.len() as f32;
                if peak - pow_to_db(recent) >= IMPULSE_DECAY_DB {
                    self.veto_until = self.veto_until.max(t0 + self.ms(TRANSIENT_VETO_MS));
                    self.evidence_ms = 0.0;
                    if self.decision == Decision::Closed {
                        self.transient_vetoes += 1;
                    }
                }
                self.pending = None;
            }
        } else if db - pow_to_db(self.sub_mean) >= ONSET_RISE_DB
            && db > self.floor.floor_db() + self.p.open_margin_db
        {
            self.pending = Some((t, db));
        }
        // ~50 ms running mean of the sub-block power.
        self.sub_mean += (p - self.sub_mean) / 50.0;
    }

    /// Voicing of the newest 40 ms (16 kHz): normalised autocorrelation peak for F0 70–400 Hz.
    fn voiced_now(&mut self) -> bool {
        for (i, v) in self.vframe.iter_mut().enumerate() {
            *v = self.vring[(self.vpos + V_RING - V_WIN + i) % V_RING];
        }
        let x = &self.vframe;
        let e_all: f32 = x.iter().map(|v| v * v).sum();
        if e_all < 1e-9 {
            return false;
        }
        // Prefix energies for the two overlapping segments of each lag.
        let mut best = 0.0f32;
        let mut e_head = e_all; // energy of x[lag..]
        let mut e_tail = e_all; // energy of x[..N-lag]
        for lag in 1..=V_LAG_MAX {
            e_head -= x[lag - 1] * x[lag - 1];
            e_tail -= x[V_WIN - lag] * x[V_WIN - lag];
            if lag < V_LAG_MIN {
                continue;
            }
            let mut r = 0.0f32;
            for i in lag..V_WIN {
                r += x[i] * x[i - lag];
            }
            let den = (e_head * e_tail).sqrt();
            if den > 1e-12 {
                best = best.max(r / den);
            }
        }
        best >= NACF_VOICED
    }

    fn push_event(&mut self, idx: u64, open: bool) {
        // A new opening back-dated over a closing that hasn't played yet cancels it.
        while self.ev_len > 0 {
            let last = (self.ev_head + self.ev_len - 1) % EVENTS;
            if self.events[last].0 >= idx {
                self.ev_len -= 1;
            } else {
                break;
            }
        }
        if self.ev_len == EVENTS {
            // Never happens at 10 ms blocks (≤ 1 event per block, the output drains them);
            // drop the oldest rather than allocate.
            self.ev_head = (self.ev_head + 1) % EVENTS;
            self.ev_len -= 1;
        }
        self.events[(self.ev_head + self.ev_len) % EVENTS] = (idx, open);
        self.ev_len += 1;
    }

    /// Analyse one block of the undelayed (denoised) signal; call [`set_vad`](Self::set_vad)
    /// first. Then pass the same block through [`delay`](Self::delay).
    pub fn analyze(&mut self, buf: &[f32]) {
        let start = self.pos;
        for (i, &x) in buf.iter().enumerate() {
            let d = self.det_lp.tick(self.det_hp.tick(x));
            self.frame_acc += d * d;
            self.frame_n += 1;
            self.blk_acc += d * d;
            self.blk_n += 1;
            if self.frame_n >= self.frame_len {
                let db = pow_to_db(self.frame_acc / self.frame_n as f32);
                self.frame_acc = 0.0;
                self.frame_n = 0;
                self.on_frame(db);
            }
            self.sub_acc += x * x;
            self.sub_n += 1;
            if self.sub_n >= self.sub_len {
                let p = self.sub_acc / self.sub_n as f32;
                self.sub_acc = 0.0;
                self.sub_n = 0;
                self.on_sub(p, start + i as u64 + 1);
            }
        }
        self.pos = start + buf.len() as u64;
        let now = self.pos;
        let block_db = pow_to_db(self.blk_acc / self.blk_n.max(1) as f32);
        self.blk_acc = 0.0;
        self.blk_n = 0;

        // Voicing (only needed while closed).
        let n16 = self.dec.process(buf, &mut self.dec_buf);
        for &v in &self.dec_buf[..n16] {
            self.vring[self.vpos] = v;
            self.vpos = (self.vpos + 1) % V_RING;
        }
        let voiced = self.decision != Decision::Closed || self.voiced_now();
        self.voiced_hist = (self.voiced_hist << 1) | voiced as u8;

        let p = self.vad_prob;
        let level_ok = block_db > self.open_threshold_db();
        let block_start = now - buf.len() as u64;
        // Where the word's level started rising: a softer threshold than opening needs, so a
        // quiet first consonant counts.
        if block_db > self.floor.floor_db() + ONSET_MARGIN_DB {
            self.level_run_start.get_or_insert(block_start);
        } else {
            self.level_run_start = None;
        }
        if p >= P_ONSET.min(self.p.vad_open) {
            self.p_run_start.get_or_insert(block_start);
        } else {
            self.p_run_start = None;
        }
        let vetoed = self.p.reject_transients && now < self.veto_until;
        // The veto delays the opening but doesn't throw the evidence away: a word that starts
        // with a plosive ("t", "k", "p") looks like a click for its first few milliseconds, and
        // discarding the voice evidence gathered meanwhile made the decision too late to
        // back-date (eval: a sentence starting with a "t" lost its first 30 ms). A snap still
        // fails: Silero doesn't stay ≥ `vad_open` for 70 ms on one, and it isn't voiced.
        // A short level dip while Silero stays sure (the closure of a "t" or "k" inside the first
        // word) pauses the evidence instead of resetting it; resetting there made the decision
        // too late to back-date (eval: a sentence lost its first 30 ms).
        let dt = buf.len() as f32 * 1e3 / self.fs;
        if p < self.p.vad_open {
            self.evidence_ms = 0.0;
            self.level_gap_ms = 0.0;
        } else if level_ok {
            self.evidence_ms += dt;
            self.level_gap_ms = 0.0;
        } else if self.level_gap_ms < LEVEL_GAP_MS {
            self.level_gap_ms += dt;
        } else {
            self.evidence_ms = 0.0;
        }
        let voiced_ok = !self.p.reject_transients || self.voiced_hist.count_ones() >= VOICED_MIN;

        match self.decision {
            Decision::Closed => {
                if self.voice_veto && self.evidence_ms >= self.p.confirm_ms && voiced_ok {
                    self.voice_vetoes += 1;
                    self.evidence_ms = 0.0;
                } else if self.evidence_ms >= self.p.confirm_ms && voiced_ok && !vetoed {
                    // Onset: whichever came first, the probability rising (minus Silero's window)
                    // or the level rising; then the pre-roll. Never before what has already left
                    // the delay line. Taking the later of the two clipped words that start soft
                    // (a level below floor + margin for the first syllable): what the earlier
                    // estimate lets through is at most ~100 ms of denoised room tone.
                    let p_onset = self
                        .p_run_start
                        .unwrap_or(block_start)
                        .saturating_sub(self.ms(VAD_WINDOW_MS));
                    let l_onset = self
                        .level_run_start
                        .unwrap_or(block_start)
                        .saturating_sub(self.ms(10.0));
                    let onset = p_onset.min(l_onset);
                    let earliest = now.saturating_sub(self.delay_len as u64);
                    let from = onset.saturating_sub(self.ms(PREROLL_MS)).max(earliest);
                    self.push_event(from, true);
                    self.decision = Decision::Open;
                    self.open_since = from;
                    self.hold_until = now + self.ms(self.p.hold_ms);
                    self.openings += 1;
                }
            }
            Decision::Open | Decision::Hold if self.voice_veto => {
                let earliest = now.saturating_sub(self.delay_len as u64);
                self.push_event(earliest.max(self.open_since), false);
                self.decision = Decision::Closed;
                self.evidence_ms = 0.0;
                self.voice_vetoes += 1;
            }
            Decision::Open | Decision::Hold => {
                // Staying open needs the voice detector *and* a level near the talker's: other
                // people's voices (babble) keep Silero up but are quieter than the person
                // at the mic, so they must not hold the gate open forever.
                if p >= self.p.vad_stay && self.near_talker(block_db) {
                    self.hold_until = now + self.ms(self.p.hold_ms);
                    self.decision = Decision::Open;
                } else {
                    self.decision = Decision::Hold;
                }
                if now >= self.hold_until && now >= self.open_since + self.ms(MIN_OPEN_MS) {
                    self.push_event(now, false);
                    self.decision = Decision::Closed;
                    self.evidence_ms = 0.0;
                }
            }
        }
        self.hist[(self.hist_n % BLOCK_HIST as u64) as usize] = (self.decision, p);
        self.hist_n += 1;
    }

    /// The main delay line: replaces `buf` with the audio `lookahead_ms` ago.
    pub fn delay(&mut self, buf: &mut [f32]) {
        let len = self.delay.len();
        for x in buf.iter_mut() {
            self.delay[self.dpos] = *x;
            let read = (self.dpos + len - self.delay_len) % len;
            *x = self.delay[read];
            self.dpos = (self.dpos + 1) % len;
        }
    }

    /// The gate's gain, applied as the chain's last multiply. Closed = exactly `0.0`.
    pub fn apply(&mut self, buf: &mut [f32]) {
        let n = buf.len() as u64;
        let lag = (self.delay_len + self.out_latency) as u64;
        let manual_target = if self.manual_mute { 0.0 } else { 1.0 };
        for (i, x) in buf.iter_mut().enumerate() {
            // Analysis index of this output sample (`pos` already counts this block).
            let a = (self.pos + i as u64).checked_sub(n + lag);
            if let Some(a) = a {
                while self.ev_len > 0 && self.events[self.ev_head].0 <= a {
                    self.target = self.events[self.ev_head].1;
                    self.ev_head = (self.ev_head + 1) % EVENTS;
                    self.ev_len -= 1;
                }
            }
            let open = if !self.p.enabled {
                true
            } else {
                a.is_some() && self.target
            };
            self.phase = if open {
                (self.phase + self.in_step).min(1.0)
            } else {
                (self.phase - self.out_step).max(0.0)
            };
            self.gain = if self.phase <= 0.0 {
                0.0
            } else if self.phase >= 1.0 {
                1.0
            } else {
                0.5 - 0.5 * (std::f32::consts::PI * self.phase).cos()
            };
            self.manual_gain =
                manual_target + self.manual_coef * (self.manual_gain - manual_target);
            if self.manual_mute && self.manual_gain < 3e-5 {
                self.manual_gain = 0.0;
            }
            let g = self.gain * self.manual_gain;
            *x = if g <= 0.0 {
                0.0
            } else if g >= 1.0 {
                *x
            } else {
                *x * g
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = 48_000.0;

    /// A voiced, speech-like tone (F0 140 Hz + harmonics), level `amp`.
    fn voice(i: usize, amp: f32) -> f32 {
        let t = i as f32 / FS;
        let mut s = 0.0;
        for h in 1..8 {
            s += (2.0 * std::f32::consts::PI * 140.0 * h as f32 * t).sin() / h as f32;
        }
        s * amp
    }

    fn noise(seed: &mut u32, amp: f32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed as f32 / u32::MAX as f32 - 0.5) * amp
    }

    /// Run the gate as the chain does (analyze → delay → apply), VAD per block from `vad`.
    fn run(g: &mut Gate, x: &[f32], vad: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(x.len());
        for (b, chunk) in x.chunks(480).enumerate() {
            let mut buf = chunk.to_vec();
            g.set_vad(vad(b));
            g.analyze(&buf);
            g.delay(&mut buf);
            g.apply(&mut buf);
            out.extend_from_slice(&buf);
        }
        out
    }

    fn quiet_room(n: usize) -> Vec<f32> {
        let mut seed = 7u32;
        (0..n).map(|_| noise(&mut seed, 0.001)).collect()
    }

    #[test]
    fn voice_opens_without_clipping_the_onset() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let onset = 24_000;
        let mut x = quiet_room(72_000);
        for (i, v) in x.iter_mut().enumerate().skip(onset) {
            *v += voice(i, 0.1);
        }
        // Silero-like: probability rises one window after the onset.
        let ob = onset / 480;
        let y = run(&mut g, &x, |b| if b >= ob + 3 { 0.9 } else { 0.05 });
        let lat = g.latency();
        assert_eq!(g.openings, 1);
        // Gain is fully up by the onset (pre-roll), so the first 30 ms come through intact.
        let n = (0.03 * FS) as usize;
        let e_out: f32 = y[onset + lat..onset + lat + n].iter().map(|v| v * v).sum();
        let e_in: f32 = x[onset..onset + n].iter().map(|v| v * v).sum();
        let db = 10.0 * (e_out / e_in).log10();
        assert!(db > -1.0, "onset energy {db:.1} dB");
        // Before the pre-roll: exact silence.
        let pre = onset + lat - (0.06 * FS) as usize;
        assert!(y[lat..pre].iter().all(|&v| v == 0.0));
    }

    /// Run with a voice-ID veto per block from `veto`.
    fn run_veto(
        g: &mut Gate,
        x: &[f32],
        vad: impl Fn(usize) -> f32,
        veto: impl Fn(usize) -> bool,
    ) -> Vec<f32> {
        let mut out = Vec::with_capacity(x.len());
        for (b, chunk) in x.chunks(480).enumerate() {
            let mut buf = chunk.to_vec();
            g.set_vad(vad(b));
            g.set_voice_veto(veto(b));
            g.analyze(&buf);
            g.delay(&mut buf);
            g.apply(&mut buf);
            out.extend_from_slice(&buf);
        }
        out
    }

    #[test]
    fn another_voice_never_opens_and_a_late_verdict_cuts_the_look_ahead() {
        let onset = 24_000;
        let mut x = quiet_room(96_000);
        for (i, v) in x.iter_mut().enumerate().skip(onset) {
            *v += voice(i, 0.1);
        }
        let ob = onset / 480;
        let vad = |b: usize| if b >= ob + 3 { 0.9 } else { 0.05 };
        // Known from the start (a voice heard a moment ago): never opens, all zeros.
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let y = run_veto(&mut g, &x, vad, |_| true);
        assert_eq!(g.openings, 0);
        assert!(y.iter().all(|&v| v == 0.0));
        assert!(g.voice_vetoes > 0);
        // Verdict 50 ms after the gate opened (the opening is back-dated to the onset, so it is
        // still in the 200 ms look-ahead): cancelled, nothing is heard.
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let y = run_veto(&mut g, &x, vad, |b| b >= ob + 10 + 5);
        assert_eq!(g.openings, 1);
        assert!(
            y.iter().all(|&v| v == 0.0),
            "nothing of the other voice plays"
        );
        // Verdict 500 ms in: what played stays, the rest of the look-ahead is cut, then silence.
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let cut = ob + 50;
        let y = run_veto(&mut g, &x, vad, |b| b >= cut);
        let heard_from = y.iter().position(|&v| v != 0.0).unwrap();
        let heard_until = y.iter().rposition(|&v| v != 0.0).unwrap();
        // The close is back-dated to the oldest audio in the look-ahead, which leaves the gate
        // right away: the output fades out from the verdict's own block (output = analysis +
        // look-ahead, so the look-ahead's worth of the other voice is never played).
        let verdict_out = (cut + 1) * 480;
        assert!(heard_from < verdict_out, "the start played");
        assert!(
            heard_until >= verdict_out && heard_until <= verdict_out + (0.08 * FS) as usize,
            "heard until {heard_until}, verdict block ends {verdict_out}"
        );
    }

    #[test]
    fn closed_output_is_exactly_zero() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let mut x = quiet_room(96_000);
        for (i, v) in x.iter_mut().enumerate().take(24_000).skip(4_800) {
            *v += voice(i, 0.1);
        }
        let y = run(
            &mut g,
            &x,
            |b| if (12..50).contains(&b) { 0.9 } else { 0.0 },
        );
        assert_eq!(g.state(), GateState::Muted);
        // From well after hold + release + look-ahead: every sample is 0.0.
        let after = 24_000 + g.latency() + (0.4 * FS) as usize;
        assert!(y[after..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn energy_alone_never_opens() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let mut x = quiet_room(48_000);
        for (i, v) in x.iter_mut().enumerate().skip(10_000) {
            *v += voice(i, 0.1);
        }
        let y = run(&mut g, &x, |_| 0.0);
        assert_eq!(g.openings, 0);
        assert!(y.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn a_snap_is_vetoed_even_if_the_vad_twitches() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let mut x = quiet_room(48_000);
        // A finger snap: a loud, unvoiced burst that has gone 40 ms later.
        let mut seed = 3u32;
        for i in 0..480 {
            x[20_000 + i] += noise(&mut seed, 1.2) * (-(i as f32) / 60.0).exp();
        }
        // Worst case: the VAD says "speech" for 100 ms around it.
        let sb = 20_000 / 480;
        let y = run(&mut g, &x, |b| {
            if (sb..sb + 10).contains(&b) {
                0.9
            } else {
                0.0
            }
        });
        assert_eq!(g.openings, 0, "vetoes {}", g.transient_vetoes);
        assert!(y.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn hold_keeps_word_gaps_open_and_hysteresis_works() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let mut x = quiet_room(96_000);
        for (i, v) in x.iter_mut().enumerate().skip(4_800) {
            *v += voice(i, 0.1);
        }
        // Opens at 0.9, then hovers at 0.4 (≥ vad_stay): stays open.
        let _ = run(&mut g, &x, |b| if b < 30 { 0.9 } else { 0.4 });
        assert_eq!(g.state(), GateState::Open);
        assert_eq!(g.openings, 1);
    }

    #[test]
    fn manual_mute_overrides() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        g.set_manual_mute(true);
        let mut x = quiet_room(48_000);
        for (i, v) in x.iter_mut().enumerate() {
            *v += voice(i, 0.1);
        }
        let y = run(&mut g, &x, |_| 0.9);
        assert_eq!(g.state(), GateState::ManualMute);
        assert_eq!(y[47_999], 0.0);
    }

    #[test]
    fn disabled_gate_passes_delayed_audio() {
        let p = GateParams {
            enabled: false,
            ..GateParams::default()
        };
        let mut g = Gate::new(p, FS);
        let x: Vec<f32> = (0..19_200).map(|i| voice(i, 0.1)).collect();
        let y = run(&mut g, &x, |_| 0.0);
        let lat = g.latency();
        // After the first fade-in, output = input delayed.
        let k = lat + 2000;
        assert!((y[k] - x[k - lat]).abs() < 1e-6);
        assert_eq!(g.state(), GateState::Bypassed);
    }
}
