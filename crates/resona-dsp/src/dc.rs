//! DC blocker and input trim.

use crate::smooth::Smoothed;
use crate::util::{db_to_lin, flush};

/// One-pole DC blocker: y[n] = x[n] - x[n-1] + R y[n-1], corner ≈ `fc`.
#[derive(Clone, Debug)]
pub struct DcBlocker {
    r: f32,
    x1: f32,
    y1: f32,
}

impl DcBlocker {
    pub fn new(fc: f32, fs: f32) -> Self {
        Self {
            r: 1.0 - 2.0 * std::f32::consts::PI * fc / fs,
            x1: 0.0,
            y1: 0.0,
        }
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let y = *x - self.x1 + self.r * self.y1;
            self.x1 = *x;
            self.y1 = flush(y);
            *x = y;
        }
    }
}

/// Smoothed gain in dB.
#[derive(Clone, Debug)]
pub struct Gain {
    g: Smoothed,
}

impl Gain {
    pub fn new(db: f32, fs: f32) -> Self {
        Self {
            g: Smoothed::new(db_to_lin(db), 15.0, fs),
        }
    }
    pub fn set_db(&mut self, db: f32) {
        self.g.set(db_to_lin(db));
    }
    pub fn set_lin(&mut self, g: f32) {
        self.g.set(g);
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        if self.g.is_settled() {
            let g = self.g.value();
            if g != 1.0 {
                buf.iter_mut().for_each(|x| *x *= g);
            }
        } else {
            for x in buf.iter_mut() {
                *x *= self.g.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removes_dc() {
        let mut d = DcBlocker::new(10.0, 48_000.0);
        let mut buf = vec![0.5f32; 48_000];
        d.process(&mut buf);
        assert!(buf[47_999].abs() < 1e-3);
    }
}
