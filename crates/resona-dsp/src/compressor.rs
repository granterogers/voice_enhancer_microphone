//! Feed-forward log-domain compressor with soft knee and auto make-up
//! (after Giannoulis, Massberg & Reiss, "Digital Dynamic Range Compressor Design", JAES 2012).

use crate::smooth::Smoothed;
use crate::util::{db_to_lin, lin_to_db, tc_coef};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub auto_makeup: bool,
    pub makeup_db: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            threshold_db: -24.0,
            ratio: 3.0,
            knee_db: 6.0,
            attack_ms: 8.0,
            release_ms: 80.0,
            auto_makeup: true,
            makeup_db: 0.0,
        }
    }
}

/// Static gain computer: returns gain change in dB (≤ 0) for an input level in dB.
pub fn gain_computer(x_db: f32, t: f32, r: f32, w: f32) -> f32 {
    let r = r.max(1.0);
    let over = x_db - t;
    let y = if 2.0 * over < -w {
        x_db
    } else if w > 0.0 && 2.0 * over.abs() <= w {
        x_db + (1.0 / r - 1.0) * (over + w / 2.0).powi(2) / (2.0 * w)
    } else {
        t + over / r
    };
    y - x_db
}

#[derive(Clone, Debug)]
pub struct Compressor {
    fs: f32,
    p: CompressorParams,
    thr: Smoothed,
    ratio: Smoothed,
    makeup: Smoothed,
    att: f32,
    rel: f32,
    gr_db: f32,
    /// Largest gain reduction in the last block (positive dB), for the meter.
    pub block_gr_db: f32,
}

impl Compressor {
    pub fn new(p: CompressorParams, fs: f32) -> Self {
        let mut c = Self {
            fs,
            p,
            thr: Smoothed::new(p.threshold_db, 30.0, fs),
            ratio: Smoothed::new(p.ratio, 30.0, fs),
            makeup: Smoothed::new(0.0, 30.0, fs),
            att: 0.0,
            rel: 0.0,
            gr_db: 0.0,
            block_gr_db: 0.0,
        };
        c.set_params(p);
        c.makeup.reset(c.makeup.target());
        c
    }
    pub fn params(&self) -> CompressorParams {
        self.p
    }
    pub fn auto_makeup_db(p: &CompressorParams) -> f32 {
        // Restore roughly what the compressor removes from speech at -18 dBFS peaks.
        -0.75 * gain_computer(-18.0, p.threshold_db, p.ratio, p.knee_db)
    }
    pub fn set_params(&mut self, p: CompressorParams) {
        self.p = p;
        self.thr.set(p.threshold_db);
        self.ratio.set(p.ratio.max(1.0));
        let mk = if p.auto_makeup {
            Self::auto_makeup_db(&p)
        } else {
            p.makeup_db
        };
        self.makeup.set(mk);
        self.att = tc_coef(p.attack_ms * 1e-3, self.fs);
        self.rel = tc_coef(p.release_ms * 1e-3, self.fs);
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        let mut max_gr = 0.0f32;
        for x in buf.iter_mut() {
            let t = self.thr.next();
            let r = self.ratio.next();
            let mk = self.makeup.next();
            let target = gain_computer(lin_to_db(x.abs()), t, r, self.p.knee_db);
            // Smooth gain (dB, ≤ 0): attack when reducing more, release when recovering.
            let c = if target < self.gr_db {
                self.att
            } else {
                self.rel
            };
            self.gr_db = target + c * (self.gr_db - target);
            max_gr = max_gr.max(-self.gr_db);
            *x *= db_to_lin(self.gr_db + mk);
        }
        self.block_gr_db = max_gr;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn static_curve() {
        // Below the knee: unity.
        assert_eq!(gain_computer(-40.0, -24.0, 3.0, 6.0), 0.0);
        // Far above: (x - t)(1/r - 1).
        let g = gain_computer(0.0, -24.0, 3.0, 6.0);
        assert!((g - (24.0 * (1.0 / 3.0 - 1.0))).abs() < 1e-4);
        // Knee is continuous at both edges.
        let a = gain_computer(-27.0, -24.0, 3.0, 6.0);
        let b = gain_computer(-21.0, -24.0, 3.0, 6.0);
        assert!(a.abs() < 1e-5);
        assert!((b - 3.0 * (1.0 / 3.0 - 1.0)).abs() < 1e-4);
        // Monotonic output level.
        let mut last = -1e9;
        for i in -800..0 {
            let x = i as f32 * 0.1;
            let y = x + gain_computer(x, -24.0, 4.0, 6.0);
            assert!(y >= last - 1e-5);
            last = y;
        }
    }

    #[test]
    fn steady_state_matches_curve() {
        let p = CompressorParams {
            auto_makeup: false,
            ..Default::default()
        };
        let mut c = Compressor::new(p, 48_000.0);
        // DC-like square wave at -6 dBFS reaches the static gain (peak detector on |x|).
        let mut buf: Vec<f32> = (0..48_000)
            .map(|i| if (i / 24) % 2 == 0 { 0.5 } else { -0.5 })
            .collect();
        c.process(&mut buf);
        let got = lin_to_db(buf[47_999].abs()) - lin_to_db(0.5);
        let want = gain_computer(lin_to_db(0.5), -24.0, 3.0, 6.0);
        assert!((got - want).abs() < 0.1, "{got} vs {want}");
        assert!((c.block_gr_db + want).abs() < 0.2);
    }
}
