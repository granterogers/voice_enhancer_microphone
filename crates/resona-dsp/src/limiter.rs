//! Look-ahead true-peak limiter.
//!
//! * Inter-sample peaks are estimated with a 4× polyphase windowed-sinc interpolator.
//! * The required gain is minimum-filtered over the look-ahead window, recovered with an exponential
//!   release, then box-averaged over the same window. Because every value inside the averaging
//!   window is already ≤ the gain needed at the peak, the averaged gain is too: the ceiling holds
//!   by construction while the gain curve stays smooth (no clicks).

use crate::util::{db_to_lin, tc_coef};

const OS: usize = 4;
const TAPS: usize = 32; // per phase
const HALF: usize = TAPS / 2; // detection delay in samples

#[derive(Clone, Debug)]
struct SlidingMin {
    vals: Vec<f32>,
    idx: Vec<u64>,
    head: usize,
    len: usize,
    window: u64,
}

impl SlidingMin {
    fn new(window: usize) -> Self {
        let cap = window + 2;
        Self {
            vals: vec![0.0; cap],
            idx: vec![0; cap],
            head: 0,
            len: 0,
            window: window as u64,
        }
    }
    #[inline]
    fn slot(&self, i: usize) -> usize {
        (self.head + i) % self.vals.len()
    }
    #[inline]
    fn push(&mut self, v: f32, n: u64) -> f32 {
        while self.len > 0 && self.vals[self.slot(self.len - 1)] >= v {
            self.len -= 1;
        }
        let s = self.slot(self.len);
        self.vals[s] = v;
        self.idx[s] = n;
        self.len += 1;
        while self.idx[self.head] + self.window <= n {
            self.head = (self.head + 1) % self.vals.len();
            self.len -= 1;
        }
        self.vals[self.head]
    }
}

#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f32,
    lookahead: usize,
    hist: [f32; TAPS],
    hist_pos: usize,
    phases: [[f32; TAPS]; OS],
    delay: Vec<f32>,
    dpos: usize,
    min: SlidingMin,
    box_buf: Vec<f32>,
    box_pos: usize,
    box_sum: f64,
    rel: f32,
    r: f32,
    n: u64,
    prev_req: f32,
    /// Max gain reduction in the last block (positive dB).
    pub block_gr_db: f32,
}

impl Limiter {
    pub fn new(ceiling_db: f32, lookahead_ms: f32, release_ms: f32, fs: f32) -> Self {
        let lookahead = ((lookahead_ms * 1e-3 * fs).round() as usize).max(1);
        let win = lookahead + 1;
        // 4× interpolation filter: Kaiser-ish (Blackman) windowed sinc, phase p evaluates at offset p/4.
        let mut phases = [[0.0f32; TAPS]; OS];
        for (p, ph) in phases.iter_mut().enumerate() {
            let frac = p as f64 / OS as f64;
            let mut sum = 0.0;
            for (k, c) in ph.iter_mut().enumerate() {
                // tap k multiplies x[t0 + k - HALF + 1]; we evaluate at t0 + frac.
                let t = (k as f64 - (HALF as f64 - 1.0)) - frac;
                let sinc = if t.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
                };
                let wpos = (t + HALF as f64) / TAPS as f64; // 0..1
                let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * wpos).cos()
                    + 0.08 * (4.0 * std::f64::consts::PI * wpos).cos();
                *c = (sinc * w.max(0.0)) as f32;
                sum += *c as f64;
            }
            for c in ph.iter_mut() {
                *c = (*c as f64 / sum) as f32;
            }
        }
        let total_delay = lookahead + HALF;
        Self {
            // Small safety margin for interpolation error of the detector.
            ceiling: db_to_lin(ceiling_db - 0.1),
            lookahead,
            hist: [0.0; TAPS],
            hist_pos: 0,
            phases,
            delay: vec![0.0; total_delay + 1],
            dpos: 0,
            min: SlidingMin::new(win),
            box_buf: vec![1.0; win],
            box_pos: 0,
            box_sum: win as f64,
            rel: tc_coef(release_ms * 1e-3, fs),
            r: 1.0,
            n: 0,
            prev_req: 1.0,
            block_gr_db: 0.0,
        }
    }

    /// Total algorithmic latency in samples.
    pub fn latency(&self) -> usize {
        self.lookahead + HALF
    }

    pub fn set_ceiling_db(&mut self, db: f32) {
        self.ceiling = db_to_lin(db - 0.1);
    }

    #[inline]
    fn true_peak(&self) -> f32 {
        let mut m = 0.0f32;
        for ph in &self.phases {
            let mut acc = 0.0f32;
            for (k, c) in ph.iter().enumerate() {
                acc += c * self.hist[(self.hist_pos + k) % TAPS];
            }
            m = m.max(acc.abs());
        }
        m
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let mut min_g = 1.0f32;
        for x in buf.iter_mut() {
            // Detection path.
            self.hist[self.hist_pos] = *x;
            self.hist_pos = (self.hist_pos + 1) % TAPS;
            let tp = self.true_peak();
            let req1 = if tp > self.ceiling {
                self.ceiling / tp
            } else {
                1.0
            };
            // The interval [s, s+1] depends on both endpoints: apply its requirement to both.
            let req = req1.min(self.prev_req);
            self.prev_req = req1;
            let m = self.min.push(req, self.n);
            self.n += 1;
            // Release toward unity, never above the windowed minimum.
            self.r = (m).min(1.0 + self.rel * (self.r - 1.0));
            // Box average over the look-ahead window.
            self.box_sum += self.r as f64 - self.box_buf[self.box_pos] as f64;
            self.box_buf[self.box_pos] = self.r;
            self.box_pos = (self.box_pos + 1) % self.box_buf.len();
            if self.box_pos == 0 {
                // Re-sum periodically to stop floating-point drift.
                self.box_sum = self.box_buf.iter().map(|&v| v as f64).sum();
            }
            let g = (self.box_sum / self.box_buf.len() as f64) as f32;
            min_g = min_g.min(g);
            // Signal path.
            let len = self.delay.len();
            self.delay[self.dpos] = *x;
            let out_pos = (self.dpos + 1) % len;
            let delayed = self.delay[out_pos];
            self.dpos = out_pos;
            // Last-resort clamp (should never engage).
            *x = (delayed * g).clamp(-1.0, 1.0);
        }
        self.block_gr_db = -crate::lin_to_db(min_g);
    }
}

/// Reference 4× true-peak meter (64 taps/phase) used by tests and the eval tool.
pub fn true_peak_4x(x: &[f32]) -> f32 {
    const T: usize = 64;
    let mut peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    for p in 1..4 {
        let frac = p as f64 / 4.0;
        let taps: Vec<f64> = (0..T)
            .map(|k| {
                let t = (k as f64 - (T as f64 / 2.0 - 1.0)) - frac;
                let s = (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t);
                let wpos = (t + T as f64 / 2.0) / T as f64;
                s * (0.42 - 0.5 * (2.0 * std::f64::consts::PI * wpos).cos()
                    + 0.08 * (4.0 * std::f64::consts::PI * wpos).cos())
            })
            .collect();
        for n in T..x.len() {
            let mut acc = 0.0f64;
            for (k, c) in taps.iter().enumerate() {
                acc += c * x[n - T + 1 + k] as f64;
            }
            peak = peak.max(acc.abs() as f32);
        }
    }
    peak
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn latency_is_reported() {
        let mut l = Limiter::new(-1.0, 1.5, 50.0, 48_000.0);
        let lat = l.latency();
        let mut b = vec![0.0f32; 256];
        b[0] = 0.1;
        l.process(&mut b);
        let pos = b.iter().position(|&v| v != 0.0).unwrap();
        assert_eq!(pos, lat);
    }

    #[test]
    fn holds_ceiling_on_sines_and_squares() {
        let ceil = db_to_lin(-1.0);
        for f in [100.0f32, 1000.0, 5000.0, 11_025.0, 15_000.0] {
            let mut l = Limiter::new(-1.0, 1.5, 50.0, 48_000.0);
            let mut b: Vec<f32> = (0..24_000)
                .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / 48_000.0 + 0.3).sin() * 2.0)
                .collect();
            l.process(&mut b);
            let tp = true_peak_4x(&b);
            assert!(
                tp <= ceil * 1.0001,
                "{f} Hz: tp {} dB",
                crate::lin_to_db(tp)
            );
        }
        let mut l = Limiter::new(-1.0, 1.5, 50.0, 48_000.0);
        let mut sq: Vec<f32> = (0..24_000)
            .map(|i| if (i / 40) % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        l.process(&mut sq);
        // A full-scale square has Gibbs overshoot; the limiter must still respect the true-peak ceiling.
        assert!(
            true_peak_4x(&sq) <= ceil * 1.0001,
            "{}",
            crate::lin_to_db(true_peak_4x(&sq))
        );
    }

    #[test]
    fn transparent_below_ceiling() {
        let mut l = Limiter::new(-1.0, 1.5, 50.0, 48_000.0);
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let mut y = x.clone();
        l.process(&mut y);
        let lat = l.latency();
        for i in lat..x.len() {
            assert!((y[i] - x[i - lat]).abs() < 1e-6);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn never_exceeds_ceiling(seed in any::<u64>(), gain in 0.5f32..8.0) {
            use rand::{Rng, SeedableRng};
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let mut l = Limiter::new(-1.0, 1.5, 50.0, 48_000.0);
            // Random bursts of (band-limited, like any real 48 kHz programme) noise and tones.
            let mut lp1 = crate::biquad::Biquad::new(crate::biquad::Coefs::lowpass(18_000.0, 0.54, 48_000.0));
            let mut lp2 = crate::biquad::Biquad::new(crate::biquad::Coefs::lowpass(18_000.0, 1.31, 48_000.0));
            let mut b: Vec<f32> = (0..9600).map(|i| {
                let burst = ((i / 480) % 3 == 0) as i32 as f32;
                let n = lp2.tick(lp1.tick((rng.gen::<f32>() * 2.0 - 1.0) * gain * burst));
                n + (i as f32 * 0.21).sin() * gain * 0.5
            }).collect();
            l.process(&mut b);
            let tp = true_peak_4x(&b);
            prop_assert!(tp <= db_to_lin(-1.0) * 1.001, "tp {} dB", crate::lin_to_db(tp));
        }
    }
}
