//! Slow AGC ("leveler"). Tracks speech RMS with a long time constant and nudges the gain toward a
//! target within ±`range_db`. Frozen while the gate is closed so silence is never pumped up.

use crate::biquad::{Biquad, Coefs};
use crate::smooth::Smoothed;
use crate::util::{db_to_lin, pow_to_db, tc_coef};

#[derive(Clone, Debug)]
pub struct Leveler {
    pub target_db: f32,
    pub range_db: f32,
    pow: f32,
    a: f32,
    gain_db: Smoothed,
    frozen: bool,
    // ITU-R BS.1770 K-weighting on the detector only (48 kHz coefficients), so the target tracks
    // perceived loudness (what the −18 LUFS check measures) rather than raw RMS.
    k1: Biquad,
    k2: Biquad,
}

/// BS.1770-4 K-weighting pre-filter (high shelf) and RLB high-pass at 48 kHz.
fn k_weighting() -> (Biquad, Biquad) {
    let shelf = Coefs {
        b0: 1.535_124_9,
        b1: -2.691_696_2,
        b2: 1.198_392_8,
        a1: -1.690_659_3,
        a2: 0.732_480_8,
    };
    let rlb = Coefs {
        b0: 1.0,
        b1: -2.0,
        b2: 1.0,
        a1: -1.990_047_5,
        a2: 0.990_072_25,
    };
    (Biquad::new(shelf), Biquad::new(rlb))
}

impl Leveler {
    pub fn new(target_db: f32, range_db: f32, tau_s: f32, fs: f32) -> Self {
        Self {
            target_db,
            range_db,
            pow: db_to_lin(target_db).powi(2),
            a: tc_coef(tau_s, fs),
            gain_db: Smoothed::new(0.0, 300.0, fs),
            frozen: false,
            k1: k_weighting().0,
            k2: k_weighting().1,
        }
    }
    pub fn set_frozen(&mut self, f: bool) {
        self.frozen = f;
    }
    pub fn gain_db(&self) -> f32 {
        self.gain_db.value()
    }
    pub fn set_target(&mut self, target_db: f32, range_db: f32) {
        self.target_db = target_db;
        self.range_db = range_db.max(0.0);
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let k = self.k2.tick(self.k1.tick(*x));
            if !self.frozen {
                self.pow = k * k + self.a * (self.pow - k * k);
                let want =
                    (self.target_db - pow_to_db(self.pow)).clamp(-self.range_db, self.range_db);
                self.gain_db.set(want);
            }
            *x *= db_to_lin(self.gain_db.next());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converges_within_range() {
        let fs = 48_000.0;
        let mut l = Leveler::new(-18.0, 6.0, 2.0, fs);
        // Sine at -24 dBFS RMS: needs +6 dB.
        let amp = db_to_lin(-24.0) * 2f32.sqrt();
        let mut b: Vec<f32> = (0..fs as usize * 12)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / fs).sin() * amp)
            .collect();
        l.process(&mut b);
        assert!((l.gain_db() - 6.0).abs() < 0.3, "{}", l.gain_db());
        // Very quiet: capped at +6.
        let mut l = Leveler::new(-18.0, 6.0, 2.0, fs);
        let mut q = vec![0.001f32; fs as usize * 12];
        l.process(&mut q);
        assert!(l.gain_db() <= 6.0 + 1e-3);
    }
    #[test]
    fn frozen_holds() {
        let mut l = Leveler::new(-18.0, 6.0, 2.0, 48_000.0);
        l.set_frozen(true);
        let mut q = vec![0.0f32; 48_000];
        l.process(&mut q);
        assert!(l.gain_db().abs() < 1e-3);
    }
}
