//! Downward expander: while the gate is open, pushes what's left between words (the denoiser's
//! residual, room tail) further down so the compressor and leveler don't lift it into a hiss.
//!
//! Voice-band RMS detector (5 ms). Below `threshold_db` the gain falls 1 dB per dB (ratio 1:2),
//! down to `range_db`. Opening is fast (2 ms) so syllables aren't softened; closing waits 30 ms,
//! then releases over 80 ms.

use crate::biquad::{Biquad, Coefs};
use crate::util::{db_to_lin, pow_to_db, tc_coef};

pub struct Expander {
    hp: Biquad,
    lp: Biquad,
    det: f32,
    det_coef: f32,
    threshold_db: f32,
    ratio: f32,
    range_db: f32,
    gain_db: f32,
    att_coef: f32,
    rel_coef: f32,
    hold: usize,
    hold_left: usize,
    pub enabled: bool,
    /// Largest reduction in the last block (dB, ≥ 0).
    pub block_gr_db: f32,
}

impl Expander {
    pub fn new(fs: f32) -> Self {
        Self {
            hp: Biquad::new(Coefs::highpass(250.0, 0.707, fs)),
            lp: Biquad::new(Coefs::lowpass(4000.0, 0.707, fs)),
            det: 0.0,
            det_coef: tc_coef(5e-3, fs),
            threshold_db: -60.0,
            ratio: 2.0,
            range_db: 12.0,
            gain_db: 0.0,
            att_coef: tc_coef(2e-3, fs),
            rel_coef: tc_coef(80e-3 / 3.0, fs),
            hold: (30e-3 * fs) as usize,
            hold_left: 0,
            enabled: true,
            block_gr_db: 0.0,
        }
    }

    /// Threshold (voice-band RMS, dBFS): typically the learnt noise floor + 8 dB.
    pub fn set_threshold_db(&mut self, db: f32) {
        if db.is_finite() {
            self.threshold_db = db.clamp(-100.0, -10.0);
        }
    }

    pub fn threshold_db(&self) -> f32 {
        self.threshold_db
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let mut max_gr = 0.0f32;
        for x in buf.iter_mut() {
            let d = self.lp.tick(self.hp.tick(*x));
            self.det = d * d + self.det_coef * (self.det - d * d);
            let level = pow_to_db(self.det);
            let target = if !self.enabled || level >= self.threshold_db {
                0.0
            } else {
                ((level - self.threshold_db) * (self.ratio - 1.0)).max(-self.range_db)
            };
            if target > self.gain_db {
                // Opening: fast.
                self.gain_db = target + self.att_coef * (self.gain_db - target);
                self.hold_left = self.hold;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.gain_db = target + self.rel_coef * (self.gain_db - target);
            }
            max_gr = max_gr.max(-self.gain_db);
            if self.gain_db < -0.01 {
                *x *= db_to_lin(self.gain_db);
            }
        }
        self.block_gr_db = max_gr;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = 48_000.0;

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / FS).sin() * amp)
            .collect()
    }

    fn rms_db(x: &[f32]) -> f32 {
        pow_to_db(x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32)
    }

    #[test]
    fn leaves_speech_alone_and_pushes_residue_down() {
        let mut e = Expander::new(FS);
        e.set_threshold_db(-55.0);
        let mut loud = tone(9600, 0.1);
        let before = rms_db(&loud[4800..]);
        e.process(&mut loud);
        assert!((rms_db(&loud[4800..]) - before).abs() < 0.1);
        // 10 dB below the threshold → about 10 dB more reduction (ratio 1:2).
        let mut quiet = tone(48_000, 10f32.powf(-62.0 / 20.0) * 1.414);
        let before = rms_db(&quiet[24_000..]);
        e.process(&mut quiet);
        let gr = before - rms_db(&quiet[24_000..]);
        assert!((5.0..=12.5).contains(&gr), "{gr}");
    }

    #[test]
    fn reduction_is_capped_by_the_range() {
        let mut e = Expander::new(FS);
        e.set_threshold_db(-40.0);
        let mut quiet = tone(48_000, 1e-4);
        let before = rms_db(&quiet[24_000..]);
        e.process(&mut quiet);
        let gr = before - rms_db(&quiet[24_000..]);
        assert!((11.5..=12.5).contains(&gr), "{gr}");
    }
}
