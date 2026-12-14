//! The voice gate ("auto-mute"): opens fast on energy, stays open and closes on VAD.
//!
//! * Detector runs on the undelayed signal; audio passes through a pre-roll delay line so the 2 ms
//!   attack completes before the first syllable reaches the output.
//! * Open when the 5 ms RMS exceeds `floor + open_margin_db` for two consecutive frames (single
//!   clicks don't qualify), or VAD probability ≥ `vad_open`.
//! * Stay open while VAD probability ≥ `vad_stay`. Hold `hold_ms` after the last speech frame
//!   (a shorter hold for energy-only openings the VAD never confirmed), then release exponentially
//!   to the duck range; after `mute_after_ms` of continuous non-speech, fade to full mute.

use crate::biquad::{Biquad, Coefs};
use crate::noise_floor::{percentile90, NoiseFloor, FRAME_MS};
use crate::util::{db_to_lin, pow_to_db, tc_coef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum GateState {
    Open = 0,
    Hold = 1,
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
    pub open_margin_db: f32,
    pub vad_open: f32,
    pub vad_stay: f32,
    pub lookahead_ms: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    pub range_db: f32,
    pub mute_after_ms: f32,
    pub comfort_noise: bool,
    /// Background-voice rejection: once the user's level is known, energy more than this far below
    /// it doesn't open the gate (VAD votes get 6 dB more room). 0 disables.
    pub talker_rel_db: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            enabled: true,
            open_margin_db: 10.0,
            vad_open: 0.5,
            vad_stay: 0.35,
            lookahead_ms: 10.0,
            attack_ms: 2.0,
            hold_ms: 400.0,
            release_ms: 200.0,
            range_db: -30.0,
            mute_after_ms: 2500.0,
            comfort_noise: false,
            talker_rel_db: TALKER_REL_DB,
        }
    }
}

impl GateParams {
    pub fn clamped(mut self) -> Self {
        self.open_margin_db = self.open_margin_db.clamp(6.0, 20.0);
        self.vad_open = self.vad_open.clamp(0.05, 0.99);
        self.vad_stay = self.vad_stay.clamp(0.01, self.vad_open);
        self.lookahead_ms = [0.0, 5.0, 10.0, 20.0]
            .into_iter()
            .min_by(|a, b| {
                (a - self.lookahead_ms)
                    .abs()
                    .total_cmp(&(b - self.lookahead_ms).abs())
            })
            .unwrap();
        self.attack_ms = self.attack_ms.clamp(0.5, 20.0);
        self.hold_ms = self.hold_ms.clamp(100.0, 1500.0);
        self.release_ms = self.release_ms.clamp(50.0, 1000.0);
        self.range_db = self.range_db.clamp(-60.0, 0.0);
        self.mute_after_ms = self.mute_after_ms.clamp(500.0, 30_000.0);
        self.talker_rel_db = if self.talker_rel_db <= 0.0 {
            0.0
        } else {
            self.talker_rel_db.clamp(12.0, 40.0)
        };
        self
    }
}

pub const MAX_LOOKAHEAD_MS: f32 = 20.0;
/// Detector frames recorded by the Calibrate flow (3 s of 5 ms frames).
pub const CALIB_FRAMES: usize = 800; // 4 s of 5 ms frames (the longest calibration step)
/// Short hold used when only the energy detector fired and VAD never confirmed speech.
const ENERGY_ONLY_HOLD_MS: f32 = 150.0;
/// Default background-voice rejection. Once the near-end talker's level is known, energy below
/// `talker − talker_rel_db` doesn't open the gate and VAD votes below `talker − talker_rel_db − 6`
/// don't count: distant voices (café babble, a colleague across the room) are speech too, but much
/// quieter than the person at the mic.
pub const TALKER_REL_DB: f32 = 26.0;
const TALKER_VAD_EXTRA_DB: f32 = 6.0;
/// Raw-input onset hint: the gate sees the denoised signal one model latency (~20 ms) after the raw
/// input. A raw voice-band frame near the talker's level (within this many dB) that has risen this
/// far above the previous 30 ms opens the gate ahead of the denoised onset — extra pre-roll at no
/// latency cost.
const RAW_HINT_BELOW_TALKER_DB: f32 = 3.0;
const RAW_HINT_RISE_DB: f32 = 12.0;
const RAW_HINT_FRAMES: u32 = 2;
const RAW_HIST: usize = 6;
/// Talker level tracker time constant (confirmed speech only).
const TALKER_TAU_MS: f32 = 3000.0;
/// Frames more than this below the talker estimate don't update it, so background voices can't drag
/// it down; a talker who gets quieter is still re-learnt gradually.
const TALKER_LEARN_WINDOW_DB: f32 = 12.0;
/// Confirmed speech frames needed before the talker level is used (200 ms).
const TALKER_MIN_FRAMES: u32 = 40;

#[derive(Clone, Debug)]
pub struct Gate {
    fs: f32,
    p: GateParams,
    pub floor: NoiseFloor,
    // pre-roll delay
    delay: Vec<f32>,
    dpos: usize,
    delay_len: usize,
    // 5 ms detector frame on the voice band
    det_hp: Biquad,
    det_lp: Biquad,
    calib: [f32; CALIB_FRAMES],
    calib_n: usize,
    calibrating: bool,
    frame_len: usize,
    frame_acc: f32,
    frame_n: usize,
    energy_hits: u32,
    strong_hits: u32,
    // state
    gain: f32,
    state: GateState,
    vad_confirmed: bool,
    talker_db: f32,
    talker_frames: u32,
    prev_frame_db: f32,
    raw_hp: Biquad,
    raw_lp: Biquad,
    raw_acc: f32,
    raw_n: usize,
    raw_hist: [f32; RAW_HIST],
    raw_idx: usize,
    raw_hits: u32,
    raw_hint: bool,
    /// Openings triggered by the raw-input onset hint (diagnostics).
    pub hint_openings: u64,
    since_speech: f32, // ms since last speech frame
    manual_mute: bool,
    manual_gain: f32,
    manual_coef: f32,
    vad_prob: f32,
    att_step: f32,
    rel_coef: f32,
    mute_coef: f32,
    noise_seed: u32,
    /// Number of closed→open transitions (for chatter metrics).
    pub openings: u64,
    /// Openings triggered by the energy detector alone (VAD below threshold).
    pub energy_openings: u64,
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
            energy_hits: 0,
            strong_hits: 0,
            gain: 0.0,
            state: GateState::Muted,
            vad_confirmed: false,
            talker_db: -120.0,
            talker_frames: 0,
            prev_frame_db: -120.0,
            raw_hp: Biquad::new(Coefs::highpass(250.0, 0.707, fs)),
            raw_lp: Biquad::new(Coefs::lowpass(4000.0, 0.707, fs)),
            raw_acc: 0.0,
            raw_n: 0,
            raw_hist: [-120.0; RAW_HIST],
            raw_idx: 0,
            raw_hits: 0,
            raw_hint: false,
            hint_openings: 0,
            since_speech: 1e9,
            manual_mute: false,
            manual_gain: 1.0,
            manual_coef: tc_coef(10e-3 / 3.0, fs),
            vad_prob: 0.0,
            att_step: 0.0,
            rel_coef: 0.0,
            mute_coef: 0.0,
            noise_seed: 0x1234_5678,
            openings: 0,
            energy_openings: 0,
        };
        g.set_params(p);
        g
    }

    pub fn params(&self) -> GateParams {
        self.p
    }

    pub fn set_params(&mut self, p: GateParams) {
        let p = p.clamped();
        self.p = p;
        self.delay_len = (p.lookahead_ms * 1e-3 * self.fs).round() as usize;
        self.att_step = 1.0 / (p.attack_ms * 1e-3 * self.fs);
        // Exponential release; time constant = release/3 so it is ~-26 dB after `release_ms`.
        self.rel_coef = tc_coef(p.release_ms * 1e-3 / 3.0, self.fs);
        self.mute_coef = tc_coef(0.1, self.fs);
        if !p.enabled {
            self.state = GateState::Bypassed;
        } else if self.state == GateState::Bypassed {
            self.state = GateState::Open;
        }
    }

    /// Pre-roll latency in samples.
    pub fn latency(&self) -> usize {
        self.delay_len
    }

    pub fn set_manual_mute(&mut self, m: bool) {
        self.manual_mute = m;
    }
    pub fn manual_mute(&self) -> bool {
        self.manual_mute
    }
    /// Latest VAD speech probability (0..1).
    pub fn set_vad(&mut self, prob: f32) {
        self.vad_prob = if prob.is_finite() {
            prob.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    pub fn state(&self) -> GateState {
        if self.manual_mute {
            GateState::ManualMute
        } else {
            self.state
        }
    }
    pub fn gain(&self) -> f32 {
        self.gain * self.manual_gain
    }

    /// Feed the raw (pre-denoiser) block. Call before [`process`](Self::process) for the same block;
    /// the denoised signal reaching the gate lags this by the model latency.
    pub fn push_raw(&mut self, buf: &[f32]) {
        if !self.p.enabled {
            return;
        }
        for &x in buf {
            let d = self.raw_lp.tick(self.raw_hp.tick(x));
            self.raw_acc += d * d;
            self.raw_n += 1;
            if self.raw_n >= self.frame_len {
                let db = pow_to_db(self.raw_acc / self.raw_n as f32);
                self.raw_acc = 0.0;
                self.raw_n = 0;
                self.on_raw_frame(db);
            }
        }
    }

    fn on_raw_frame(&mut self, db: f32) {
        let base = self.raw_hist.iter().copied().fold(f32::MAX, f32::min);
        self.raw_hist[self.raw_idx] = db;
        self.raw_idx = (self.raw_idx + 1) % RAW_HIST;
        let talker_known = self.talker_frames >= TALKER_MIN_FRAMES && self.p.talker_rel_db > 0.0;
        if talker_known
            && db > self.talker_db - RAW_HINT_BELOW_TALKER_DB
            && db - base > RAW_HINT_RISE_DB
        {
            self.raw_hits += 1;
        } else {
            self.raw_hits = 0;
        }
        if self.raw_hits >= RAW_HINT_FRAMES {
            self.raw_hint = true;
        }
    }

    /// Learnt level of the near-end talker (voice-band 5 ms frames, dBFS), once known.
    pub fn talker_db(&self) -> Option<f32> {
        (self.talker_frames >= TALKER_MIN_FRAMES).then_some(self.talker_db)
    }

    /// Start recording detector frames for calibration (the user is silent).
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
        // Mean of the frames clearly above the noise, then refined to the same window the online
        // tracker uses (frames within 10 dB of the estimate), so the two agree.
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

    fn on_frame(&mut self, frame_db: f32) {
        if self.calibrating && self.calib_n < CALIB_FRAMES {
            self.calib[self.calib_n] = frame_db;
            self.calib_n += 1;
        }
        let frame_ms = FRAME_MS;
        let thr = self.floor.floor_db() + self.p.open_margin_db;
        let talker_known = self.talker_frames >= TALKER_MIN_FRAMES && self.p.talker_rel_db > 0.0;
        let thr_e = if talker_known {
            thr.max(self.talker_db - self.p.talker_rel_db)
        } else {
            thr
        };
        let vad_level_ok =
            !talker_known || frame_db > self.talker_db - self.p.talker_rel_db - TALKER_VAD_EXTRA_DB;
        let energy = frame_db > thr_e;
        self.energy_hits = if energy { self.energy_hits + 1 } else { 0 };
        // A decaying transient (click, clink, slam) drops fast frame to frame; a voice onset rises
        // or holds. Strong frames only chain while the level isn't collapsing.
        let sustained = frame_db > self.prev_frame_db - 6.0;
        self.strong_hits = if frame_db > thr_e + 10.0 && (self.strong_hits == 0 || sustained) {
            self.strong_hits + 1
        } else {
            0
        };
        self.prev_frame_db = frame_db;
        let was_open = matches!(self.state, GateState::Open | GateState::Hold);
        let vad_speech = vad_level_ok
            && (self.vad_prob >= self.p.vad_open || (was_open && self.vad_prob >= self.p.vad_stay));
        // Energy onset: 10 ms well above the threshold (speech onsets rise 30–40 dB), or 15 ms
        // above it. Single transients (key clicks, cup clinks) don't qualify.
        let hint = std::mem::take(&mut self.raw_hint);
        let speech = vad_speech || self.strong_hits >= 2 || self.energy_hits >= 3 || hint;
        if hint && !was_open {
            self.hint_openings += 1;
        }
        // Learn the talker's level from confirmed, clearly-voiced frames.
        // Once known, only frames near the current estimate count (louder background voices and
        // laughter don't drag it down).
        let near_talker = !talker_known || frame_db > self.talker_db - TALKER_LEARN_WINDOW_DB;
        if was_open
            && self.vad_prob >= self.p.vad_open
            && vad_level_ok
            && near_talker
            && frame_db > thr + 6.0
        {
            let a = if self.talker_frames < TALKER_MIN_FRAMES {
                1.0 / (self.talker_frames + 1) as f32
            } else {
                frame_ms / TALKER_TAU_MS
            };
            self.talker_db += a * (frame_db - self.talker_db);
            self.talker_frames = self.talker_frames.saturating_add(1);
        }
        if speech {
            if !was_open {
                self.openings += 1;
                if !vad_speech {
                    self.energy_openings += 1;
                }
                self.vad_confirmed = false;
            }
            if vad_speech {
                self.vad_confirmed = true;
            }
            self.since_speech = 0.0;
            self.state = GateState::Open;
        } else {
            self.since_speech += frame_ms;
            let hold = if self.vad_confirmed {
                self.p.hold_ms
            } else {
                ENERGY_ONLY_HOLD_MS
            };
            self.state = if self.since_speech <= hold {
                GateState::Hold
            } else if self.since_speech <= self.p.mute_after_ms {
                GateState::Ducked
            } else {
                GateState::Muted
            };
        }
        // Learn the noise level only from frames the VAD considers non-speech.
        self.floor
            .push_frame(frame_db, self.vad_prob >= self.p.vad_stay);
    }

    /// Process one block in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        let duck = db_to_lin(self.p.range_db);
        let manual_target = if self.manual_mute { 0.0 } else { 1.0 };
        for x in buf.iter_mut() {
            let input = *x;
            // Detector (voice band).
            let d = self.det_lp.tick(self.det_hp.tick(input));
            self.frame_acc += d * d;
            self.frame_n += 1;
            if self.frame_n >= self.frame_len {
                let db = pow_to_db(self.frame_acc / self.frame_n as f32);
                self.frame_acc = 0.0;
                self.frame_n = 0;
                self.on_frame(db);
            }
            // Gain trajectory.
            if !self.p.enabled {
                self.gain = (self.gain + self.att_step).min(1.0);
            } else {
                match self.state {
                    GateState::Open | GateState::Hold | GateState::Bypassed => {
                        self.gain = (self.gain + self.att_step).min(1.0);
                    }
                    GateState::Ducked => {
                        if self.gain > duck {
                            self.gain = duck + self.rel_coef * (self.gain - duck);
                        } else {
                            self.gain = (self.gain + self.att_step * duck).min(duck);
                        }
                    }
                    GateState::Muted | GateState::ManualMute => {
                        let tgt = 0.0;
                        let c = if self.gain > duck {
                            self.rel_coef
                        } else {
                            self.mute_coef
                        };
                        self.gain = tgt + c * (self.gain - tgt);
                        if self.gain < 3e-5 {
                            self.gain = 0.0;
                        }
                    }
                }
            }
            self.manual_gain =
                manual_target + self.manual_coef * (self.manual_gain - manual_target);
            if self.manual_mute && self.manual_gain < 3e-5 {
                self.manual_gain = 0.0;
            }
            // Pre-roll delay line.
            let len = self.delay.len();
            self.delay[self.dpos] = input;
            let read = (self.dpos + len - self.delay_len) % len;
            let delayed = self.delay[read];
            self.dpos = (self.dpos + 1) % len;
            let mut y = delayed * self.gain * self.manual_gain;
            if self.p.comfort_noise && self.gain == 0.0 && !self.manual_mute {
                // xorshift white noise at about -70 dBFS RMS
                self.noise_seed ^= self.noise_seed << 13;
                self.noise_seed ^= self.noise_seed >> 17;
                self.noise_seed ^= self.noise_seed << 5;
                let r = (self.noise_seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
                y += r * 0.000_547; // uniform: rms = a/sqrt(3) ≈ 3.16e-4 = -70 dBFS
            }
            *x = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = 48_000.0;

    fn run(g: &mut Gate, x: &mut [f32], vad: impl Fn(usize) -> f32) {
        for (b, chunk) in x.chunks_mut(480).enumerate() {
            g.set_vad(vad(b));
            g.process(chunk);
        }
    }

    #[test]
    fn opens_before_onset_thanks_to_preroll() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let onset = 24_000;
        let mut x: Vec<f32> = (0..48_000)
            .map(|i| {
                if i >= onset {
                    (i as f32 * 0.07).sin() * 0.2
                } else {
                    0.0
                }
            })
            .collect();
        let orig = x.clone();
        run(&mut g, &mut x, |_| 0.0);
        let lat = g.latency();
        // Energy in the first 30 ms after the onset (aligned for latency) is ≥ -3 dB of the original.
        let n = (0.03 * FS) as usize;
        let e_out: f32 = x[onset + lat..onset + lat + n].iter().map(|v| v * v).sum();
        let e_in: f32 = orig[onset..onset + n].iter().map(|v| v * v).sum();
        assert!(
            10.0 * (e_out / e_in).log10() > -3.0,
            "{}",
            10.0 * (e_out / e_in).log10()
        );
    }

    #[test]
    fn ducks_then_mutes() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        let mut x: Vec<f32> = (0..FS as usize * 5)
            .map(|i| {
                if i < 4800 * 2 {
                    (i as f32 * 0.07).sin() * 0.2
                } else {
                    (i as f32 * 0.07).sin() * 1e-4
                }
            })
            .collect();
        run(&mut g, &mut x, |b| if b < 20 { 0.9 } else { 0.0 });
        assert_eq!(g.state(), GateState::Muted);
        assert_eq!(g.gain(), 0.0);
        let tail = &x[x.len() - 4800..];
        assert!(tail.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn vad_hysteresis_keeps_open() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-40.0);
        let mut x = vec![0.001f32; 48_000];
        // VAD opens at 0.6, then hovers at 0.4 (≥ stay threshold): must remain open.
        run(&mut g, &mut x, |b| if b < 5 { 0.6 } else { 0.4 });
        assert_eq!(g.state(), GateState::Open);
    }

    #[test]
    fn manual_mute_overrides() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.set_manual_mute(true);
        let mut x = vec![0.5f32; 4800];
        run(&mut g, &mut x, |_| 1.0);
        assert_eq!(g.state(), GateState::ManualMute);
        assert_eq!(x[4799], 0.0);
    }

    #[test]
    fn single_click_does_not_open() {
        let mut g = Gate::new(GateParams::default(), FS);
        g.floor.calibrate(-70.0);
        // A quiet room (≈ −70 dBFS hiss), not digital silence, then one key click.
        let mut seed = 1u32;
        let mut x: Vec<f32> = (0..48_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.001
            })
            .collect();
        for i in 0..48 {
            x[10_000 + i] += 0.5 * (-(i as f32) / 10.0).exp();
        }
        run(&mut g, &mut x, |_| 0.0);
        assert_eq!(g.openings, 0);
    }
}
