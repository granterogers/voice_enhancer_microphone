//! Parallel tape-style saturation plus a high-frequency harmonic exciter.

use crate::biquad::{Biquad, Coefs};
use crate::smooth::Smoothed;

#[derive(Clone, Debug)]
pub struct Saturator {
    wet: Smoothed,
    exciter: Smoothed,
    drive: f32,
    hp1: Biquad,
    hp2: Biquad,
}

impl Saturator {
    /// `wet` 0..1 (default 0.15), `exciter_db` level of the >3 kHz harmonics (default -20 dB).
    pub fn new(wet: f32, exciter_db: f32, fs: f32) -> Self {
        Self {
            wet: Smoothed::new(wet, 20.0, fs),
            exciter: Smoothed::new(Self::exciter_gain(exciter_db), 20.0, fs),
            drive: 2.0,
            hp1: Biquad::new(Coefs::highpass(3000.0, 0.707, fs)),
            hp2: Biquad::new(Coefs::highpass(3000.0, 0.707, fs)),
        }
    }
    fn exciter_gain(db: f32) -> f32 {
        if db <= -90.0 {
            0.0
        } else {
            crate::db_to_lin(db)
        }
    }
    pub fn set(&mut self, wet: f32, exciter_db: f32) {
        self.wet.set(wet.clamp(0.0, 1.0));
        self.exciter.set(Self::exciter_gain(exciter_db));
    }
    pub fn set_off(&mut self) {
        self.wet.set(0.0);
        self.exciter.set(0.0);
    }
    pub fn is_silent(&self) -> bool {
        self.wet.is_settled()
            && self.wet.value() == 0.0
            && self.exciter.is_settled()
            && self.exciter.value() == 0.0
    }
    /// Tape-like soft-clip curve with unity small-signal gain.
    #[inline]
    fn curve(&self, x: f32) -> f32 {
        (self.drive * x).tanh() / self.drive
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        if self.is_silent() {
            return;
        }
        for x in buf.iter_mut() {
            let w = self.wet.next();
            let e = self.exciter.next();
            let dry = *x;
            let sat = self.curve(dry);
            let h = self.hp1.tick(dry);
            let harm = self.hp2.tick((8.0 * h).tanh() / 8.0);
            *x = dry + w * (sat - dry) + e * harm;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtle_at_speech_level() {
        let mut s = Saturator::new(0.15, -20.0, 48_000.0);
        let mut b: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 200.0 * i as f32 / 48_000.0).sin() * 0.1)
            .collect();
        let orig = b.clone();
        s.process(&mut b);
        let err: f32 = b
            .iter()
            .zip(&orig)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 0.01, "{err}");
    }
    #[test]
    fn off_is_identity() {
        let mut s = Saturator::new(0.0, -100.0, 48_000.0);
        let mut b = vec![0.5f32; 100];
        s.process(&mut b);
        assert!(b.iter().all(|&x| x == 0.5));
    }
}
