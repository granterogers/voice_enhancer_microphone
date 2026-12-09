//! Split-band de-esser. The 5–8 kHz band is isolated with a constant-gain band-pass; the remainder
//! (`x - band`) is untouched, so the band can be attenuated without colouring the rest of the voice.
//! The threshold is automatic: the band is reduced when it dominates the wide-band envelope.

use crate::biquad::{Biquad, Coefs};
use crate::util::{db_to_lin, lin_to_db, tc_coef};

#[derive(Clone, Debug)]
pub struct DeEsser {
    bp: Biquad,
    env_band: f32,
    env_full: f32,
    env_att: f32,
    env_rel: f32,
    gr_db: f32,
    g_att: f32,
    g_rel: f32,
    /// Max reduction in dB (positive).
    pub max_reduction_db: f32,
    /// Band-to-wideband ratio (dB) above which reduction starts.
    pub relative_threshold_db: f32,
    pub block_gr_db: f32,
}

impl DeEsser {
    pub fn new(max_reduction_db: f32, fs: f32) -> Self {
        // Centre at the geometric mean of 5 and 8 kHz.
        let fc = (5000.0f32 * 8000.0).sqrt();
        Self {
            bp: Biquad::new(Coefs::bandpass(fc, fc / 3000.0 * 0.7, fs)),
            env_band: 0.0,
            env_full: 0.0,
            env_att: tc_coef(0.5e-3, fs),
            env_rel: tc_coef(20e-3, fs),
            gr_db: 0.0,
            g_att: tc_coef(1e-3, fs),
            g_rel: tc_coef(60e-3, fs),
            max_reduction_db,
            relative_threshold_db: -9.0,
            block_gr_db: 0.0,
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let mut max_gr = 0.0f32;
        for x in buf.iter_mut() {
            let band = self.bp.tick(*x);
            let rest = *x - band;
            let (ab, af) = (band.abs(), x.abs());
            let cb = if ab > self.env_band {
                self.env_att
            } else {
                self.env_rel
            };
            self.env_band = ab + cb * (self.env_band - ab);
            let cf = if af > self.env_full {
                self.env_att
            } else {
                self.env_rel
            };
            self.env_full = af + cf * (self.env_full - af);
            let rel_db = lin_to_db(self.env_band) - lin_to_db(self.env_full.max(1e-9));
            let abs_db = lin_to_db(self.env_band);
            let target = if abs_db > -55.0 {
                -(rel_db - self.relative_threshold_db).clamp(0.0, self.max_reduction_db)
            } else {
                0.0
            };
            let c = if target < self.gr_db {
                self.g_att
            } else {
                self.g_rel
            };
            self.gr_db = target + c * (self.gr_db - target);
            max_gr = max_gr.max(-self.gr_db);
            let wet = rest + band * db_to_lin(self.gr_db);
            *x = wet;
        }
        self.block_gr_db = max_gr;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(f: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / 48_000.0).sin() * amp)
            .collect()
    }
    fn rms(b: &[f32]) -> f32 {
        (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
    }
    #[test]
    fn reduces_sibilance_keeps_body() {
        let mut d = DeEsser::new(6.0, 48_000.0);
        let mut s = tone(6000.0, 9600, 0.3);
        let before = rms(&s[4800..]);
        d.process(&mut s);
        let after = rms(&s[4800..]);
        let red = 20.0 * (before / after).log10();
        assert!(red >= 3.0, "6 kHz reduced only {red} dB");
        assert!(red <= 6.5);

        let mut d = DeEsser::new(6.0, 48_000.0);
        let mut b = tone(1000.0, 9600, 0.3);
        let before = rms(&b[4800..]);
        d.process(&mut b);
        let after = rms(&b[4800..]);
        assert!((20.0 * (before / after).log10()).abs() < 0.1);
    }
    #[test]
    fn transparent_below_threshold() {
        // A mix dominated by 1 kHz with a little 6 kHz must not trigger reduction.
        let mut d = DeEsser::new(6.0, 48_000.0);
        let a = tone(1000.0, 9600, 0.3);
        let b = tone(6000.0, 9600, 0.02);
        let mut m: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        d.process(&mut m);
        assert!(d.block_gr_db < 0.5);
    }
}
