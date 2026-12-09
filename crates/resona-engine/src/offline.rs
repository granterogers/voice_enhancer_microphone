//! Offline (file-to-file) processing and latency measurement, shared by the CLI and tests.

use crate::engine::{create, Engine};
use crate::ml::MlMode;
use crate::params::EngineParams;
use resona_ai::HOP;

/// Process a whole 48 kHz mono buffer. The output is trimmed by the engine latency so it lines up
/// sample-for-sample with the input. Uses the deterministic `Sync` ML mode.
pub fn process_buffer(
    params: EngineParams,
    input: &[f32],
    calibrated_floor_db: Option<f32>,
) -> anyhow::Result<(Vec<f32>, Engine)> {
    let (mut e, _c) = create(params, MlMode::Sync, true)?;
    if let Some(f) = calibrated_floor_db {
        e.calibrate_floor(f);
    }
    let lat = e.latency();
    let total = input.len() + lat;
    let blocks = total.div_ceil(HOP);
    let mut out = Vec::with_capacity(blocks * HOP);
    let mut inb = [0.0f32; HOP];
    let mut outb = [0.0f32; HOP];
    for b in 0..blocks {
        for (i, v) in inb.iter_mut().enumerate() {
            *v = *input.get(b * HOP + i).unwrap_or(&0.0);
        }
        e.process_block(&inb, &mut outb);
        out.extend_from_slice(&outb);
    }
    let aligned = out[lat..lat + input.len()].to_vec();
    Ok((aligned, e))
}

/// Measure the in-engine latency with a click train (correlation peak), using parameters that
/// keep clicks audible (denoiser attenuation limit 10 dB, gate disabled).
pub fn measure_latency(mut params: EngineParams) -> anyhow::Result<(usize, usize)> {
    params.atten_limit_db = 10.0;
    params.gate.enabled = false;
    let (mut e, _c) = create(params, MlMode::Sync, false)?;
    let reported = e.latency();
    let n = HOP * 300;
    let mut x = vec![0.0f32; n];
    for k in 0..20 {
        let at = HOP * 50 + k * 4321;
        for j in 0..48 {
            x[at + j] = (j as f32 * 1.3).sin() * 0.3 * (-(j as f32) / 12.0).exp();
        }
    }
    let mut y = vec![0.0f32; n];
    for (i, o) in x.chunks(HOP).zip(y.chunks_mut(HOP)) {
        e.process_block(i, o);
    }
    let mut best = (0usize, f64::MIN);
    for lag in 0..(HOP * 8) {
        let c: f64 = (0..n - lag).map(|i| x[i] as f64 * y[i + lag] as f64).sum();
        if c > best.1 {
            best = (lag, c);
        }
    }
    Ok((best.0, reported))
}
