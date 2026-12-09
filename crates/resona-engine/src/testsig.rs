//! Deterministic synthetic test signals (no copyrighted audio).

use std::f64::consts::PI;

/// A crude but speech-like signal: glottal pulse train (100–180 Hz, intonation) through three
/// formant resonances, syllable-rate amplitude modulation, and 1.2 s phrases separated by 0.8 s
/// pauses. Deterministic in `t` (seconds).
pub fn voice_like(t: f64) -> f64 {
    let phrase = t % 2.0;
    if phrase > 1.2 {
        return 0.0;
    }
    let syl = (PI * phrase / 0.2).sin().abs().powf(0.6);
    let f0 = 130.0 + 30.0 * (2.0 * PI * 0.7 * t).sin();
    let phase = (f0 * t).fract();
    // Sum of formant-shaped harmonics (cheap additive approximation).
    let mut s = 0.0;
    for h in 1..40 {
        let f = f0 * h as f64;
        let formant = |fc: f64, bw: f64| 1.0 / (1.0 + ((f - fc) / bw).powi(2));
        let amp =
            formant(700.0, 150.0) + 0.6 * formant(1200.0, 200.0) + 0.3 * formant(2600.0, 300.0);
        s += amp / h as f64 * (2.0 * PI * h as f64 * phase).sin();
    }
    0.12 * syl * s
}

/// Speech onsets of [`voice_like`] (seconds) within `[0, dur)`.
pub fn voice_like_onsets(dur: f64) -> Vec<f64> {
    (0..)
        .map(|k| k as f64 * 2.0)
        .take_while(|&t| t < dur)
        .collect()
}

/// Deterministic white noise generator.
pub struct Noise(u64);
impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    pub fn white(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}
