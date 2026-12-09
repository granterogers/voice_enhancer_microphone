//! Parameter smoothing so slider moves never click.

use crate::util::tc_coef;

/// One-pole exponential smoother. `next()` advances one sample.
#[derive(Clone, Debug)]
pub struct Smoothed {
    current: f32,
    target: f32,
    coef: f32,
}

impl Smoothed {
    /// `tau_ms` is the time constant (≈ 63 % of the way). 10–30 ms is typical.
    pub fn new(value: f32, tau_ms: f32, fs: f32) -> Self {
        Self {
            current: value,
            target: value,
            coef: tc_coef(tau_ms * 1e-3, fs),
        }
    }
    pub fn set(&mut self, target: f32) {
        self.target = target;
    }
    /// Jump immediately (use only when output is silent, e.g. at init).
    pub fn reset(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn value(&self) -> f32 {
        self.current
    }
    pub fn is_settled(&self) -> bool {
        (self.current - self.target).abs() <= 1e-5 * (1.0 + self.target.abs())
    }
    #[inline]
    #[allow(clippy::should_implement_trait)] // per-sample tick, not an iterator
    pub fn next(&mut self) -> f32 {
        self.current = self.target + self.coef * (self.current - self.target);
        if self.is_settled() {
            self.current = self.target;
        }
        self.current
    }
    /// Advance `n` samples at once (closed form) and return the new value.
    pub fn advance(&mut self, n: usize) -> f32 {
        self.current = self.target + self.coef.powi(n as i32) * (self.current - self.target);
        if self.is_settled() {
            self.current = self.target;
        }
        self.current
    }
}

/// Click-free bypass: crossfades between dry and processed signal.
#[derive(Clone, Debug)]
pub struct BypassFade {
    mix: Smoothed,
}

impl BypassFade {
    pub fn new(enabled: bool, fs: f32) -> Self {
        Self {
            mix: Smoothed::new(if enabled { 1.0 } else { 0.0 }, 10.0, fs),
        }
    }
    pub fn set_enabled(&mut self, on: bool) {
        self.mix.set(if on { 1.0 } else { 0.0 });
    }
    pub fn enabled(&self) -> bool {
        self.mix.target() > 0.5
    }
    /// True when fully bypassed and settled: the stage can be skipped entirely.
    pub fn fully_bypassed(&self) -> bool {
        self.mix.target() == 0.0 && self.mix.is_settled()
    }
    /// True when fully enabled and settled: no dry copy is needed.
    pub fn fully_enabled(&self) -> bool {
        self.mix.target() == 1.0 && self.mix.is_settled()
    }
    /// Mix `wet` (in place) with `dry`.
    pub fn mix(&mut self, dry: &[f32], wet: &mut [f32]) {
        for (w, d) in wet.iter_mut().zip(dry) {
            let m = self.mix.next();
            *w = *d + m * (*w - *d);
        }
    }
    /// Advance without mixing (when the stage is skipped).
    pub fn advance(&mut self, n: usize) {
        self.mix.advance(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converges() {
        let mut s = Smoothed::new(0.0, 10.0, 48_000.0);
        s.set(1.0);
        for _ in 0..48_00 {
            s.next();
        }
        assert!((s.value() - 1.0).abs() < 1e-3);
        for _ in 0..48_000 {
            s.next();
        }
        assert!(s.is_settled());
    }
    #[test]
    fn advance_matches_steps() {
        let mut a = Smoothed::new(0.0, 20.0, 48_000.0);
        let mut b = a.clone();
        a.set(2.0);
        b.set(2.0);
        for _ in 0..480 {
            a.next();
        }
        b.advance(480);
        assert!((a.value() - b.value()).abs() < 1e-4);
    }
}
