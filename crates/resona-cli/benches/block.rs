//! Criterion benchmark: per-block processing time of every built-in preset.

use criterion::{criterion_group, criterion_main, Criterion};
use resona_engine::offline::OfflineSession;
use resona_engine::testsig::{voice_like, Noise};

fn bench(c: &mut Criterion) {
    let mut noise = Noise::new(1);
    let input: Vec<f32> = (0..480 * 200)
        .map(|i| voice_like(i as f64 / 48_000.0) as f32 + noise.white() * 0.02)
        .collect();
    for p in resona_engine::builtin_presets() {
        let Ok(mut s) = OfflineSession::new(p.params, true) else {
            continue;
        };
        let mut out = [0.0f32; 480];
        let mut b = 0;
        c.bench_function(&format!("block/{}", p.id), |bench| {
            bench.iter(|| {
                let i = b % 200;
                s.engine
                    .process_block(&input[i * 480..(i + 1) * 480], &mut out);
                b += 1;
            })
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
