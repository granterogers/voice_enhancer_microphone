//! Timing helpers shared by the engine's warm-up benchmark and the CLI.

use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Timing {
    pub p50_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub mean_ms: f64,
}

impl Timing {
    pub fn from_samples(mut v: Vec<f64>) -> Self {
        if v.is_empty() {
            return Self::default();
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let q = |f: f64| v[((v.len() - 1) as f64 * f).round() as usize];
        Self {
            p50_ms: q(0.5),
            p99_ms: q(0.99),
            max_ms: *v.last().unwrap(),
            mean_ms: v.iter().sum::<f64>() / v.len() as f64,
        }
    }
}

/// Time `f` over `n` calls (after `warm` untimed calls).
pub fn time_calls(warm: usize, n: usize, mut f: impl FnMut(usize)) -> Timing {
    for i in 0..warm {
        f(i);
    }
    let mut v = Vec::with_capacity(n);
    for i in 0..n {
        let t = Instant::now();
        f(warm + i);
        v.push(t.elapsed().as_secs_f64() * 1e3);
    }
    Timing::from_samples(v)
}
