//! Noise-level tracker for the gate's energy detector, over 5 ms frames.
//!
//! Minimum statistics alone sit far below the *typical* level of non-stationary noise (keyboard,
//! babble, HVAC with transients), which makes "floor + 10 dB" fire constantly. Instead we track a
//! high quantile (90th percentile) of the frame energy in non-speech frames with an asymmetric
//! stochastic-approximation update, which converges to the quantile and moves slowly (tens of
//! seconds for a 10 dB change). A fast minimum-statistics guard pulls the estimate down quickly if
//! the noise genuinely disappears. `calibrate` sets the level directly from a recorded silence.

pub const FRAME_MS: f32 = 5.0;
const SUBWINDOWS: usize = 6;
/// Quantile being tracked.
const Q: f32 = 0.9;

#[derive(Clone, Debug)]
pub struct NoiseFloor {
    floor_db: f32,
    up_step: f32,
    down_step: f32,
    sub_min: [f32; SUBWINDOWS],
    cur_min: f32,
    frames_in_sub: usize,
    frames_per_sub: usize,
    sub_idx: usize,
    min_db: f32,
    max_db: f32,
}

impl NoiseFloor {
    /// `rise_db_per_s`: how fast the estimate can rise when every frame is above it.
    pub fn new(initial_db: f32, rise_db_per_s: f32) -> Self {
        let frame_rate = 1000.0 / FRAME_MS;
        let up = rise_db_per_s / frame_rate;
        Self {
            floor_db: initial_db,
            up_step: up,
            // Equilibrium at quantile Q: P(x > q)·up = P(x < q)·down.
            down_step: up * (1.0 - Q) / Q,
            sub_min: [f32::INFINITY; SUBWINDOWS],
            cur_min: f32::INFINITY,
            frames_in_sub: 0,
            frames_per_sub: (0.5 * frame_rate) as usize,
            sub_idx: 0,
            min_db: -75.0,
            max_db: -20.0,
        }
    }
    pub fn floor_db(&self) -> f32 {
        self.floor_db
    }
    /// Set the level directly (from the Calibrate flow).
    pub fn calibrate(&mut self, floor_db: f32) {
        self.floor_db = floor_db.clamp(self.min_db, self.max_db);
        self.sub_min = [f32::INFINITY; SUBWINDOWS];
        self.cur_min = f32::INFINITY;
    }
    /// Feed one 5 ms frame energy (dBFS). `speech` frames update only the minimum guard.
    pub fn push_frame(&mut self, frame_db: f32, speech: bool) {
        // Minimum statistics over ~3 s: if the estimate sits far above every recent frame, the
        // noise has gone away.
        self.cur_min = self.cur_min.min(frame_db);
        self.frames_in_sub += 1;
        if self.frames_in_sub >= self.frames_per_sub {
            self.sub_min[self.sub_idx] = self.cur_min;
            self.sub_idx = (self.sub_idx + 1) % SUBWINDOWS;
            self.cur_min = f32::INFINITY;
            self.frames_in_sub = 0;
            let window_min = self.sub_min.iter().copied().fold(f32::INFINITY, f32::min);
            if window_min.is_finite() && window_min + 20.0 < self.floor_db {
                // Noise vanished (e.g. moved to a quiet room): drop quickly but not instantly.
                self.floor_db -= 0.5 * (self.floor_db - (window_min + 20.0));
            }
        }
        if !speech {
            if frame_db > self.floor_db {
                self.floor_db += self.up_step;
            } else {
                self.floor_db -= self.down_step;
            }
        }
        self.floor_db = self.floor_db.clamp(self.min_db, self.max_db);
    }
}

/// 90th percentile of a slice of dB values, in place (used by calibration; no allocation).
pub fn percentile90(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return -200.0;
    }
    let k = ((v.len() - 1) as f32 * Q).round() as usize;
    let (_, x, _) = v.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *x
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracks_high_quantile_slowly() {
        let mut n = NoiseFloor::new(-60.0, 1.0);
        // Noise alternating -55/-45 dB (90th pct ≈ -45): converges near the top, not the bottom.
        for i in 0..(200 * 120) {
            n.push_frame(if i % 2 == 0 { -55.0 } else { -45.0 }, false);
        }
        assert!(
            n.floor_db() > -47.0 && n.floor_db() < -44.0,
            "{}",
            n.floor_db()
        );
        // Speech frames don't move it.
        let f = n.floor_db();
        for _ in 0..2000 {
            n.push_frame(-10.0, true);
        }
        assert!((n.floor_db() - f).abs() < 1e-3);
        // Slow: 1 s of +20 dB noise moves it ≤ 1 dB.
        let mut n = NoiseFloor::new(-60.0, 1.0);
        for _ in 0..200 {
            n.push_frame(-40.0, false);
        }
        assert!(n.floor_db() < -58.9);
        n.calibrate(-45.0);
        assert_eq!(n.floor_db(), -45.0);
    }
    #[test]
    fn drops_when_noise_disappears() {
        let mut n = NoiseFloor::new(-30.0, 1.0);
        for _ in 0..(200 * 10) {
            n.push_frame(-80.0, false);
        }
        assert!(n.floor_db() < -50.0, "{}", n.floor_db());
    }
    #[test]
    fn p90() {
        let mut v: Vec<f32> = (0..101).map(|i| i as f32).collect();
        assert_eq!(percentile90(&mut v), 90.0);
    }
}
