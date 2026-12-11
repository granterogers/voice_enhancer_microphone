//! RBJ "Audio EQ Cookbook" biquads (transposed direct form II), first-order sections, the 3rd-order
//! Butterworth high-pass and smoothed EQ bands.

use crate::smooth::Smoothed;
use crate::util::flush;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Normalised biquad coefficients (a0 == 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Coefs {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }

    fn w0(f: f32, fs: f32) -> (f64, f64, f64) {
        let f = (f as f64).clamp(1.0, fs as f64 * 0.49);
        let w0 = 2.0 * PI * f / fs as f64;
        (w0, w0.cos(), w0.sin())
    }

    pub fn lowpass(f: f32, q: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let alpha = s / (2.0 * q as f64);
        Self::norm(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }
    pub fn highpass(f: f32, q: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let alpha = s / (2.0 * q as f64);
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }
    /// Band-pass with constant 0 dB peak gain.
    pub fn bandpass(f: f32, q: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let alpha = s / (2.0 * q as f64);
        Self::norm(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }
    pub fn peaking(f: f32, q: f32, gain_db: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let alpha = s / (2.0 * q as f64);
        Self::norm(
            1.0 + alpha * a,
            -2.0 * c,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * c,
            1.0 - alpha / a,
        )
    }
    /// Low shelf with shelf slope S = 1.
    pub fn low_shelf(f: f32, gain_db: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let alpha = s / 2.0 * 2f64.sqrt(); // S = 1
        let sq = 2.0 * a.sqrt() * alpha;
        Self::norm(
            a * ((a + 1.0) - (a - 1.0) * c + sq),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - sq),
            (a + 1.0) + (a - 1.0) * c + sq,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - sq,
        )
    }
    /// High shelf with shelf slope S = 1.
    pub fn high_shelf(f: f32, gain_db: f32, fs: f32) -> Self {
        let (_, c, s) = Self::w0(f, fs);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let alpha = s / 2.0 * 2f64.sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        Self::norm(
            a * ((a + 1.0) + (a - 1.0) * c + sq),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - sq),
            (a + 1.0) - (a - 1.0) * c + sq,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - sq,
        )
    }
    /// First-order high-pass (bilinear transform), stored as a biquad.
    pub fn highpass1(f: f32, fs: f32) -> Self {
        let k = (PI * (f as f64).clamp(1.0, fs as f64 * 0.49) / fs as f64).tan();
        let a0 = k + 1.0;
        Self::norm(1.0, -1.0, 0.0, a0, k - 1.0, 0.0)
    }
    /// First-order low-pass (bilinear transform), stored as a biquad.
    pub fn lowpass1(f: f32, fs: f32) -> Self {
        let k = (PI * (f as f64).clamp(1.0, fs as f64 * 0.49) / fs as f64).tan();
        let a0 = k + 1.0;
        Self::norm(k, k, 0.0, a0, k - 1.0, 0.0)
    }

    /// Analytic magnitude response in dB at frequency `f`.
    pub fn magnitude_db(&self, f: f32, fs: f32) -> f32 {
        let w = 2.0 * PI * f as f64 / fs as f64;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let (b0, b1, b2, a1, a2) = (
            self.b0 as f64,
            self.b1 as f64,
            self.b2 as f64,
            self.a1 as f64,
            self.a2 as f64,
        );
        let nr = b0 + b1 * c1 + b2 * c2;
        let ni = -(b1 * s1 + b2 * s2);
        let dr = 1.0 + a1 * c1 + a2 * c2;
        let di = -(a1 * s1 + a2 * s2);
        let mag2 = (nr * nr + ni * ni) / (dr * dr + di * di);
        (10.0 * mag2.log10()) as f32
    }
}

/// Transposed direct form II biquad.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub c: Coefs,
    z1: f32,
    z2: f32,
}

impl Biquad {
    pub fn new(c: Coefs) -> Self {
        Self {
            c,
            z1: 0.0,
            z2: 0.0,
        }
    }
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
    #[inline(always)]
    pub fn tick(&mut self, x: f32) -> f32 {
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = flush(c.b1 * x - c.a1 * y + self.z2);
        self.z2 = flush(c.b2 * x - c.a2 * y);
        y
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            *x = self.tick(*x);
        }
    }
}

/// 3rd-order Butterworth high-pass (18 dB/oct): first-order section + biquad with Q = 1.
#[derive(Clone, Debug)]
pub struct Highpass3 {
    s1: Biquad,
    s2: Biquad,
    freq: Smoothed,
    fs: f32,
    counter: usize,
}

impl Highpass3 {
    pub fn new(freq: f32, fs: f32) -> Self {
        let mut h = Self {
            s1: Biquad::new(Coefs::IDENTITY),
            s2: Biquad::new(Coefs::IDENTITY),
            freq: Smoothed::new(freq, 20.0, fs),
            fs,
            counter: 0,
        };
        h.update(freq);
        h
    }
    fn update(&mut self, f: f32) {
        self.s1.c = Coefs::highpass1(f, self.fs);
        self.s2.c = Coefs::highpass(f, 1.0, self.fs);
    }
    pub fn set_freq(&mut self, f: f32) {
        self.freq.set(f);
    }
    pub fn magnitude_db(&self, f: f32) -> f32 {
        self.s1.c.magnitude_db(f, self.fs) + self.s2.c.magnitude_db(f, self.fs)
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            if !self.freq.is_settled() {
                let f = self.freq.next();
                self.counter += 1;
                if self.counter.is_multiple_of(16) {
                    self.update(f);
                }
            }
            *x = self.s2.tick(self.s1.tick(*x));
        }
    }
}

/// EQ band kinds used by the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    Peak,
    LowShelf,
    HighShelf,
}

/// A smoothed EQ band. Disabling it fades the gain to 0 dB, which is naturally click-free.
#[derive(Clone, Debug)]
pub struct EqBand {
    pub kind: BandKind,
    bq: Biquad,
    freq: Smoothed,
    q: Smoothed,
    gain: Smoothed,
    enabled: bool,
    target_gain: f32,
    fs: f32,
    counter: usize,
}

impl EqBand {
    pub fn new(kind: BandKind, freq: f32, q: f32, gain_db: f32, enabled: bool, fs: f32) -> Self {
        let g = if enabled { gain_db } else { 0.0 };
        let mut b = Self {
            kind,
            bq: Biquad::new(Coefs::IDENTITY),
            freq: Smoothed::new(freq, 20.0, fs),
            q: Smoothed::new(q, 20.0, fs),
            gain: Smoothed::new(g, 20.0, fs),
            enabled,
            target_gain: gain_db,
            fs,
            counter: 0,
        };
        b.recompute();
        b
    }
    pub fn coefs_for(kind: BandKind, f: f32, q: f32, g: f32, fs: f32) -> Coefs {
        match kind {
            BandKind::Peak => Coefs::peaking(f, q, g, fs),
            BandKind::LowShelf => Coefs::low_shelf(f, g, fs),
            BandKind::HighShelf => Coefs::high_shelf(f, g, fs),
        }
    }
    fn recompute(&mut self) {
        self.bq.c = Self::coefs_for(
            self.kind,
            self.freq.value(),
            self.q.value(),
            self.gain.value(),
            self.fs,
        );
    }
    pub fn set(&mut self, freq: f32, q: f32, gain_db: f32) {
        self.freq.set(freq);
        self.q.set(q.max(0.1));
        self.target_gain = gain_db;
        self.gain.set(if self.enabled { gain_db } else { 0.0 });
    }
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.gain.set(if on { self.target_gain } else { 0.0 });
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn coefs(&self) -> Coefs {
        self.bq.c
    }
    fn settled(&self) -> bool {
        self.freq.is_settled() && self.q.is_settled() && self.gain.is_settled()
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        if !self.enabled && self.settled() && self.gain.value() == 0.0 {
            // Exact identity; keep state flowing to avoid a click when re-enabled.
            self.bq.reset();
            return;
        }
        for x in buf.iter_mut() {
            if !self.settled() {
                self.freq.next();
                self.q.next();
                self.gain.next();
                self.counter += 1;
                if self.counter.is_multiple_of(8) || self.settled() {
                    self.recompute();
                }
            }
            *x = self.bq.tick(*x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = 48_000.0;

    /// Measure the steady-state gain of a processor at `f` with a sine.
    fn measure(mut p: impl FnMut(&mut [f32]), f: f32) -> f32 {
        let n = 48_000;
        let mut buf: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / FS).sin() * 0.25)
            .collect();
        p(&mut buf);
        let tail = &buf[n / 2..];
        let rms = (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
        20.0 * (rms / (0.25 / 2f32.sqrt())).log10()
    }

    #[test]
    fn filters_match_analytic_response() {
        let designs = [
            Coefs::peaking(4000.0, 0.8, 3.0, FS),
            Coefs::peaking(300.0, 1.0, -3.0, FS),
            Coefs::low_shelf(150.0, 2.0, FS),
            Coefs::high_shelf(11_000.0, 2.0, FS),
            Coefs::highpass(80.0, 1.0, FS),
            Coefs::lowpass(8000.0, 0.707, FS),
            Coefs::bandpass(6300.0, 1.4, FS),
            Coefs::highpass1(80.0, FS),
        ];
        for c in designs {
            for f in [50.0, 100.0, 300.0, 1000.0, 4000.0, 10_000.0, 15_000.0] {
                let mut bq = Biquad::new(c);
                let measured = measure(|b| bq.process(b), f);
                let analytic = c.magnitude_db(f, FS);
                if analytic > -40.0 {
                    assert!(
                        (measured - analytic).abs() < 0.5,
                        "{c:?} at {f}: measured {measured} analytic {analytic}"
                    );
                }
            }
        }
    }

    #[test]
    fn design_targets() {
        assert!((Coefs::peaking(4000.0, 0.8, 3.0, FS).magnitude_db(4000.0, FS) - 3.0).abs() < 0.01);
        assert!((Coefs::low_shelf(150.0, 2.0, FS).magnitude_db(20.0, FS) - 2.0).abs() < 0.1);
        assert!(
            (Coefs::high_shelf(11_000.0, 2.0, FS).magnitude_db(20_000.0, FS) - 2.0).abs() < 0.2
        );
        assert!(
            Coefs::bandpass(6300.0, 1.4, FS)
                .magnitude_db(6300.0, FS)
                .abs()
                < 0.01
        );
    }

    #[test]
    fn highpass3_is_18db_per_octave() {
        let h = Highpass3::new(80.0, FS);
        // -3 dB at the corner (Butterworth).
        assert!(
            (h.magnitude_db(80.0) + 3.01).abs() < 0.1,
            "{}",
            h.magnitude_db(80.0)
        );
        // ~18 dB/oct well below the corner.
        let slope = h.magnitude_db(20.0) - h.magnitude_db(10.0);
        assert!((slope - 18.0).abs() < 1.0, "slope {slope}");
        assert!(h.magnitude_db(1000.0).abs() < 0.01);
        let mut h2 = Highpass3::new(80.0, FS);
        let m = measure(|b| h2.process(b), 40.0);
        assert!((m - h.magnitude_db(40.0)).abs() < 0.5);
    }

    #[test]
    fn disabled_band_is_transparent() {
        let mut b = EqBand::new(BandKind::Peak, 900.0, 1.4, -2.0, false, FS);
        let m = measure(|x| b.process(x), 900.0);
        assert!(m.abs() < 0.01);
    }
}
