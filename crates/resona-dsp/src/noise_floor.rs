//! Minimum-statistics noise-floor tracker over 5 ms frames.
//!
//! The floor is the minimum frame energy over a ~3 s span (kept as 6 sub-window minima of 0.5 s),
//! followed slowly upward (τ = `up_tau_s`, tens of seconds) and faster downward. `calibrate` sets it
//! directly from a recorded silence.

use crate::util::tc_coef;

pub const FRAME_MS: f32 = 5.0;
const SUBWINDOWS: usize = 6;

#[derive(Clone, Debug)]
pub struct NoiseFloor {
    floor_db: f32,
    sub_min: [f32; SUBWINDOWS],
    cur_min: f32,
    frames_in_sub: usize,
    frames_per_sub: usize,
    sub_idx: usize,
    up: f32,
    down: f32,
    min_db: f32,
    max_db: f32,
}

impl NoiseFloor {
    pub fn new(initial_db: f32, up_tau_s: f32) -> Self {
        let frame_rate = 1000.0 / FRAME_MS;
        Self {
            floor_db: initial_db,
            sub_min: [f32::INFINITY; SUBWINDOWS],
            cur_min: f32::INFINITY,
            frames_in_sub: 0,
            frames_per_sub: (0.5 * frame_rate) as usize,
            sub_idx: 0,
            up: tc_coef(up_tau_s, frame_rate),
            down: tc_coef(1.0, frame_rate),
            min_db: -75.0,
            max_db: -20.0,
        }
    }
    pub fn floor_db(&self) -> f32 {
        self.floor_db
    }
    /// Set the floor directly (from the Calibrate flow). Resets the minimum tracker.
    pub fn calibrate(&mut self, floor_db: f32) {
        self.floor_db = floor_db.clamp(self.min_db, self.max_db);
        self.sub_min = [f32::INFINITY; SUBWINDOWS];
        self.cur_min = f32::INFINITY;
    }
    /// Feed one 5 ms frame energy (dBFS RMS).
    pub fn push_frame(&mut self, frame_db: f32) {
        self.cur_min = self.cur_min.min(frame_db);
        self.frames_in_sub += 1;
        if self.frames_in_sub >= self.frames_per_sub {
            self.sub_min[self.sub_idx] = self.cur_min;
            self.sub_idx = (self.sub_idx + 1) % SUBWINDOWS;
            self.cur_min = f32::INFINITY;
            self.frames_in_sub = 0;
        }
        let m = self.sub_min.iter().copied().fold(self.cur_min, f32::min);
        if m.is_finite() {
            let c = if m > self.floor_db {
                self.up
            } else {
                self.down
            };
            self.floor_db = (m + c * (self.floor_db - m)).clamp(self.min_db, self.max_db);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracks_minimum_slowly() {
        let mut n = NoiseFloor::new(-60.0, 20.0);
        // Noise at -50 dB with speech bursts at -20: floor rises slowly toward -50, ignores speech.
        for i in 0..(200 * 60) {
            n.push_frame(if (i / 100) % 3 == 0 { -20.0 } else { -50.0 });
        }
        assert!(
            n.floor_db() > -52.0 && n.floor_db() <= -49.9,
            "{}",
            n.floor_db()
        );
        // Rising too slowly to follow a 1 s speech burst.
        let mut n = NoiseFloor::new(-60.0, 20.0);
        for _ in 0..200 {
            n.push_frame(-20.0);
        }
        assert!(n.floor_db() < -55.0);
        n.calibrate(-45.0);
        assert_eq!(n.floor_db(), -45.0);
    }
}
