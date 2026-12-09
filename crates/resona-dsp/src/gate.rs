//! The voice gate ("auto-mute"): opens fast on energy, stays open and closes on VAD.
//!
//! * Detector runs on the undelayed signal; audio passes through a pre-roll delay line so the 2 ms
//!   attack completes before the first syllable reaches the output.
//! * Open when the 5 ms RMS exceeds `floor + open_margin_db` for two consecutive frames (single
//!   clicks don't qualify), or VAD probability ≥ `vad_open`.
//! * Stay open while VAD probability ≥ `vad_stay`. Hold `hold_ms` after the last speech frame
//!   (a shorter hold for energy-only openings the VAD never confirmed), then release exponentially
//!   to the duck range; after `mute_after_ms` of continuous non-speech, fade to full mute.

use crate::noise_floor::{NoiseFloor, FRAME_MS};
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
        self
    }
}

pub const MAX_LOOKAHEAD_MS: f32 = 20.0;
/// Short hold used when only the energy detector fired and VAD never confirmed speech.
const ENERGY_ONLY_HOLD_MS: f32 = 150.0;

#[derive(Clone, Debug)]
pub struct Gate {
    fs: f32,
    p: GateParams,
    pub floor: NoiseFloor,
    // pre-roll delay
    delay: Vec<f32>,
    dpos: usize,
    delay_len: usize,
    // 5 ms detector frame
    frame_len: usize,
    frame_acc: f32,
    frame_n: usize,
    energy_hits: u32,
    // state
    gain: f32,
    state: GateState,
    vad_confirmed: bool,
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
}

impl Gate {
    pub fn new(p: GateParams, fs: f32) -> Self {
        let max_delay = (MAX_LOOKAHEAD_MS * 1e-3 * fs) as usize + 1;
        let mut g = Self {
            fs,
            p,
            floor: NoiseFloor::new(-65.0, 20.0),
            delay: vec![0.0; max_delay + 1],
            dpos: 0,
            delay_len: 0,
            frame_len: (FRAME_MS * 1e-3 * fs) as usize,
            frame_acc: 0.0,
            frame_n: 0,
            energy_hits: 0,
            gain: 0.0,
            state: GateState::Muted,
            vad_confirmed: false,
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
        self.mute_coef = tc_coef(0.25, self.fs);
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

    fn on_frame(&mut self, frame_db: f32) {
        let frame_ms = FRAME_MS;
        let energy = frame_db > self.floor.floor_db() + self.p.open_margin_db;
        self.energy_hits = if energy { self.energy_hits + 1 } else { 0 };
        let was_open = matches!(self.state, GateState::Open | GateState::Hold);
        let vad_speech =
            self.vad_prob >= self.p.vad_open || (was_open && self.vad_prob >= self.p.vad_stay);
        let speech = vad_speech || self.energy_hits >= 2;
        if speech {
            if !was_open {
                self.openings += 1;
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
        // Minimum statistics ignore loud (speech) frames by construction.
        self.floor.push_frame(frame_db);
    }

    /// Process one block in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        let duck = db_to_lin(self.p.range_db);
        let manual_target = if self.manual_mute { 0.0 } else { 1.0 };
        for x in buf.iter_mut() {
            let input = *x;
            // Detector.
            self.frame_acc += input * input;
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
        let mut x = vec![0.0f32; 48_000];
        for i in 0..48 {
            x[10_000 + i] = 0.5 * (-(i as f32) / 10.0).exp();
        }
        run(&mut g, &mut x, |_| 0.0);
        assert_eq!(g.openings, 0);
    }
}
