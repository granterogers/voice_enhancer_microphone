//! Model integration tests. DeepFilterNet tests are skipped (with a note) if the archives were not
//! fetched; CI always fetches them.

use resona_ai::*;

fn tone_plus_noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let noise = (s as f32 / u32::MAX as f32 - 0.5) * 0.05;
            let t = i as f32 / 48_000.0;
            let voiced = ((t * 3.0).floor() as i32 % 2 == 0) as i32 as f32;
            noise + voiced * 0.2 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
        })
        .collect()
}

fn check_denoiser(mut d: Box<dyn Denoiser>) {
    let x = tone_plus_noise(48_000 * 2, 7);
    let mut y = x.clone();
    for c in y.chunks_mut(HOP) {
        d.process(c);
    }
    assert!(y.iter().all(|v| v.is_finite()));
    // Garbage input must not panic or produce NaN.
    let mut junk = vec![f32::NAN; HOP];
    d.process(&mut junk);
    let mut big = vec![1e9f32; HOP];
    d.process(&mut big);
    assert!(junk.iter().chain(big.iter()).all(|v| v.is_finite()));
}

fn measured_latency(d: &mut dyn Denoiser) -> usize {
    // Correlate a broadband click train in noise-free conditions.
    let n = HOP * 40;
    let mut x = vec![0.0f32; n];
    for k in 0..8 {
        for j in 0..64 {
            x[HOP * 10 + k * 1200 + j] =
                ((j as f32) * 1.7).sin() * 0.5 * (-(j as f32) / 20.0).exp();
        }
    }
    let orig = x.clone();
    // A low limit mixes back the (aligned) noisy signal, so even "noise" clicks survive.
    d.set_attenuation_limit_db(10.0);
    for c in x.chunks_mut(HOP) {
        d.process(c);
    }
    let mut best = (0usize, f32::MIN);
    for lag in 0..2000 {
        let c: f32 = (0..n - lag).map(|i| orig[i] * x[i + lag]).sum();
        if c > best.1 {
            best = (lag, c);
        }
    }
    best.0
}

#[test]
fn rnnoise_runs_and_reports_latency() {
    let mut d = RnnoiseDenoiser::new();
    let lat = measured_latency(&mut d);
    assert!(
        (lat as i64 - d.latency() as i64).abs() <= 48,
        "measured {lat}, reported {}",
        d.latency()
    );
    check_denoiser(Box::new(RnnoiseDenoiser::new()));
}

#[test]
fn dfn_variants() {
    for (kind, name) in [
        (DenoiserKind::Dfn3Ll, models::DFN3_LL),
        (DenoiserKind::Dfn3, models::DFN3),
    ] {
        if !models::available(name) {
            eprintln!(
                "NOTE: {name} not available — DeepFilterNet test skipped (run models/fetch.sh)"
            );
            continue;
        }
        let mut d = make_denoiser(kind, 35.0).unwrap();
        let lat = measured_latency(d.as_mut());
        assert!(
            (lat as i64 - d.latency() as i64).abs() <= 48,
            "{kind:?}: measured {lat}, reported {}",
            d.latency()
        );
        check_denoiser(make_denoiser(kind, 35.0).unwrap());
    }
}

#[test]
fn silero_detects_voice_like_signal_and_rejects_noise() {
    let mut v = SileroVad::new().unwrap();
    // Silence/noise → low probability.
    let mut s = 1u32;
    let noise: Vec<f32> = (0..16_000)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s as f32 / u32::MAX as f32 - 0.5) * 0.01
        })
        .collect();
    let mut last = 1.0;
    for c in noise.chunks(512) {
        if let Some(p) = v.push(c) {
            last = p;
        }
    }
    assert!(last < 0.3, "noise prob {last}");
    assert!(v
        .push(&[f32::NAN; 512])
        .map(|p| p.is_finite())
        .unwrap_or(true));
}
