//! §7.2 robustness, smoothing and latency tests for the full chain.

use proptest::prelude::*;
use resona_engine::testsig::{voice_like, Noise};
use resona_engine::*;

const HOP: usize = 480;

fn engine(p: EngineParams) -> Engine {
    create(p, MlMode::Sync, false).unwrap().0
}

fn light() -> EngineParams {
    // RNNoise keeps these tests independent of the downloaded DeepFilterNet archives.
    EngineParams {
        denoiser: DenoiserKind::Rnnoise,
        ..Default::default()
    }
}

fn run(e: &mut Engine, x: &[f32]) -> Vec<f32> {
    let mut y = vec![0.0; x.len()];
    for (i, o) in x.chunks(HOP).zip(y.chunks_mut(HOP)) {
        e.process_block(i, o);
    }
    y
}

#[test]
fn survives_hostile_inputs() {
    let n = HOP * 200;
    let mut noise = Noise::new(3);
    let inputs: Vec<(&str, Vec<f32>)> = vec![
        ("silence", vec![0.0; n]),
        ("denormal", vec![1e-39; n]),
        ("dc", vec![0.9; n]),
        (
            "square",
            (0..n)
                .map(|i| if (i / 60) % 2 == 0 { 1.0 } else { -1.0 })
                .collect(),
        ),
        ("random", (0..n).map(|_| noise.white()).collect()),
        (
            "nan",
            (0..n)
                .map(|i| if i % 97 == 0 { f32::NAN } else { 0.1 })
                .collect(),
        ),
        (
            "inf",
            (0..n)
                .map(|i| if i % 13 == 0 { f32::INFINITY } else { -0.3 })
                .collect(),
        ),
        ("huge", vec![1e20; n]),
    ];
    for kind in [DenoiserKind::Off, DenoiserKind::Rnnoise] {
        for (name, x) in &inputs {
            let mut e = engine(EngineParams {
                denoiser: kind,
                ..Default::default()
            });
            let y = run(&mut e, x);
            assert!(
                y.iter().all(|v| v.is_finite()),
                "{kind:?}/{name}: non-finite output"
            );
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak <= 1.0, "{kind:?}/{name}: peak {peak}");
        }
    }
}

/// Largest second difference of the output, i.e. a step/click detector. A 200 Hz sine at full
/// scale has |Δ²| ≤ 7e-4; a −40 dBFS click is 1e-2.
///
/// Windows that touch the output safety clamp (±1.0) are skipped: with the limiter off and
/// +30 dB of stacked boosts the tone is hard-clipped every cycle, and the corners of the flat
/// tops look like clicks to this detector even though no parameter changed. Clipping is
/// covered by `survives_hostile_inputs`; this test is about transients from parameter jumps.
fn max_second_diff(y: &[f32]) -> f32 {
    y.windows(3)
        .filter(|w| w.iter().all(|v| v.abs() < 0.999))
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

/// Random parameter jumps every block, driven by `seed`; returns the worst click in the output.
fn worst_click_after_jumps(seed: u64) -> f32 {
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let mut p = EngineParams {
        denoiser: DenoiserKind::Off,
        ..Default::default()
    };
    p.gate.enabled = false;
    let mut e = engine(p);
    let n = HOP * 150;
    let x: Vec<f32> = (0..n)
        .map(|i| (2.0 * std::f32::consts::PI * 200.0 * i as f32 / 48_000.0).sin() * 0.3)
        .collect();
    let mut y = vec![0.0; n];
    for (b, (i, o)) in x.chunks(HOP).zip(y.chunks_mut(HOP)).enumerate() {
        if b > 10 {
            let mut q = p;
            q.input_trim_db = rng.gen_range(-12.0..12.0);
            q.hp_hz = rng.gen_range(20.0..300.0);
            q.hp_enabled = rng.gen_bool(0.5);
            q.eq.mud_db = rng.gen_range(-12.0..12.0);
            q.eq.presence_db = rng.gen_range(-12.0..12.0);
            q.eq.presence_hz = rng.gen_range(1500.0..8000.0);
            q.eq.warmth_db = rng.gen_range(-12.0..12.0);
            q.eq.air_enabled = rng.gen_bool(0.5);
            q.eq.boxy_enabled = rng.gen_bool(0.5);
            q.comp.enabled = rng.gen_bool(0.5);
            q.comp.ratio = rng.gen_range(1.0..10.0);
            q.comp.threshold_db = rng.gen_range(-40.0..0.0);
            q.sat_enabled = rng.gen_bool(0.5);
            q.sat_wet = rng.gen_range(0.0..1.0);
            q.deesser_enabled = rng.gen_bool(0.5);
            q.leveler_enabled = rng.gen_bool(0.5);
            q.limiter_enabled = rng.gen_bool(0.5);
            q.bypass_all = rng.gen_bool(0.2);
            e_apply(&mut e, q);
        }
        e.process_block(i, o);
    }
    max_second_diff(&y[HOP * 10..])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    /// Random parameter jumps every block never produce a click louder than −40 dBFS.
    #[test]
    fn parameter_jumps_never_click(seed in any::<u64>()) {
        let d = worst_click_after_jumps(seed);
        prop_assert!(d < 0.01, "click of {} dBFS", 20.0 * d.log10());
    }
}

/// Seeds that once failed. 3162199749871641982 stacks +6 dB trim, +10 dB warmth and +10 dB mud
/// with the limiter off, so the output sits on the safety clamp (see `max_second_diff`).
/// 1084068720132429 clicked at −24 dBFS when the de-hiss recomputed biquad shelf coefficients
/// while its gain moved.
const CLICK_REGRESSION_SEEDS: &[u64] = &[3162199749871641982, 1084068720132429];

#[test]
fn parameter_jumps_regressions() {
    for &seed in CLICK_REGRESSION_SEEDS {
        let d = worst_click_after_jumps(seed);
        assert!(d < 0.01, "seed {seed}: click of {} dBFS", 20.0 * d.log10());
    }
}

/// Apply parameters directly through a throwaway controller-less path.
fn e_apply(e: &mut Engine, p: EngineParams) {
    e.set_params_direct(p);
}

#[test]
fn latency_readout_matches_measurement() {
    for (name, p) in [
        ("rnnoise", light()),
        (
            "off",
            EngineParams {
                denoiser: DenoiserKind::Off,
                ..Default::default()
            },
        ),
    ] {
        let (measured, reported) = resona_engine::offline::measure_latency(p).unwrap();
        assert!(
            (measured as i64 - reported as i64).abs() <= 48,
            "{name}: measured {measured} reported {reported}"
        );
    }
}

#[test]
fn default_preset_latency_within_budget() {
    if !resona_ai::models::available(resona_ai::models::DFN3_LL) {
        eprintln!("NOTE: DeepFilterNet archives not fetched — default-latency test skipped");
        return;
    }
    let (measured, reported) =
        resona_engine::offline::measure_latency(EngineParams::default()).unwrap();
    let ms = measured as f32 / 48.0;
    assert!(
        (measured as i64 - reported as i64).abs() <= 48,
        "measured {measured} reported {reported}"
    );
    // DeepFilterNet3 LL (~20 ms) + worker block (10 ms) + the gate's look-ahead (200 ms) +
    // limiter.
    assert!(ms <= 245.0, "default in-engine latency {ms} ms > 245 ms");
}

#[test]
fn voice_passes_and_non_speech_stays_exactly_silent() {
    let n = 48_000 * 6;
    let x: Vec<f32> = (0..n)
        .map(|i| voice_like(i as f64 / 48_000.0) as f32)
        .collect();
    let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
    // Gate off: the chain passes the voice.
    let mut p = light();
    p.gate.enabled = false;
    let (y, _e) = resona_engine::offline::process_buffer(p, &x, Some(-70.0)).unwrap();
    assert!(rms(&y[4800..48_000]) > 0.01);
    // Gate on: whenever the gate is closed (before and after this block), the block is exactly
    // zero: the gate is the chain's last multiply, so nothing after it lifts residual noise.
    let (mut e, _c) = create(light(), MlMode::Sync, true).unwrap();
    e.calibrate_floor(-70.0);
    let mut out = [0.0f32; HOP];
    let mut was_closed = true;
    let mut closed_blocks = 0;
    for chunk in x.chunks(HOP) {
        e.process_block(chunk, &mut out);
        let closed = e.gate_state() == resona_dsp::gate::GateState::Muted;
        if closed && was_closed {
            closed_blocks += 1;
            assert!(out.iter().all(|&v| v == 0.0));
        }
        was_closed = closed;
    }
    assert!(closed_blocks > 100, "{closed_blocks}");
}
