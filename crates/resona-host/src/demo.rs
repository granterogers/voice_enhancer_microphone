//! A real-time demo backend: synthetic speech-like phrases over room noise, paced at 10 ms.
//! Used on non-Windows hosts (UI development, screenshots) and by `--demo`.

use resona_engine::{AudioBackend, BlockProcessor, RunStats};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct DemoBackend {
    pub noise: f32,
}

impl Default for DemoBackend {
    fn default() -> Self {
        Self { noise: 0.01 }
    }
}

impl AudioBackend for DemoBackend {
    fn name(&self) -> &str {
        "demo"
    }
    fn run(
        &mut self,
        proc: &mut dyn BlockProcessor,
        stop: &AtomicBool,
    ) -> anyhow::Result<RunStats> {
        let mut inp = [0.0f32; 480];
        let mut out = [0.0f32; 480];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut lp = 0.0f32;
        let start = Instant::now();
        let mut n = 0u64;
        proc.prepare_thread();
        while !stop.load(Ordering::Acquire) {
            for (j, v) in inp.iter_mut().enumerate() {
                let t = (n * 480 + j as u64) as f64 / 48_000.0;
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let white = (seed >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
                lp += 0.05 * (white - lp);
                *v = 0.35 * resona_engine::testsig::voice_like(t) as f32 + self.noise * 4.0 * lp;
            }
            proc.process_block(&inp, &mut out);
            n += 1;
            let due = start + Duration::from_millis(10 * n);
            if let Some(d) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
        }
        Ok(RunStats {
            seconds: start.elapsed().as_secs_f64(),
            ..Default::default()
        })
    }
}
