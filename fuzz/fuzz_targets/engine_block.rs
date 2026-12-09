//! The DSP entry point must survive arbitrary input samples (NaN, Inf, denormals, full scale) and
//! arbitrary parameter changes between blocks, and always produce finite output within ±1.
#![no_main]
use libfuzzer_sys::fuzz_target;
use resona_engine::DenoiserKind;
use resona_engine::{create, EngineParams, MlMode};

fuzz_target!(|data: &[u8]| {
    let mut p = EngineParams::default();
    p.denoiser = DenoiserKind::Off;
    let Ok((mut engine, _c)) = create(p, MlMode::Sync, false) else {
        return;
    };
    let mut out = [0.0f32; 480];
    let mut blk = [0.0f32; 480];
    for chunk in data.chunks(480 * 4 + 4) {
        let (ctl, samples) = chunk.split_at(chunk.len().min(4));
        if let [a, b, c, d] = *ctl {
            // Jump a few parameters to arbitrary values.
            let mut q = p;
            q.input_trim_db = f32::from_bits(u32::from_le_bytes([a, b, c, d]));
            q.gate.hold_ms = a as f32 * 10.0;
            q.gate.lookahead_ms = (b % 4) as f32 * 5.0;
            q.comp.enabled = c & 1 == 1;
            q.bypass_all = d & 1 == 1;
            engine.set_params_direct(q);
        }
        blk.fill(0.0);
        for (i, w) in samples.chunks_exact(4).enumerate().take(480) {
            blk[i] = f32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        engine.process_block(&blk, &mut out);
        for &y in &out {
            assert!(y.is_finite() && y.abs() <= 1.0 + 1e-6, "bad output {y}");
        }
    }
});
