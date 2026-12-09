//! Stream adapter tests through the virtual backend: clock drift, jitter, device changes.

use resona_engine::adapter::Passthrough;
use resona_engine::backend::{simulate, SimConfig, SimEvent, SimHooks};
use resona_engine::StreamFormat;
use std::sync::atomic::AtomicBool;

fn run(cfg: &SimConfig) -> resona_engine::RunStats {
    let stop = AtomicBool::new(false);
    let mut src = |b: &mut [f32], _f: StreamFormat, t: f64| {
        for (i, v) in b.iter_mut().enumerate() {
            *v = ((t + i as f64 * 1e-5) * 900.0).sin() as f32 * 0.2;
        }
    };
    let mut sink = |_b: &[f32], _f: StreamFormat| {};
    simulate(
        cfg,
        &mut Passthrough,
        &mut src,
        &mut sink,
        &mut SimHooks::default(),
        &stop,
    )
}

/// ±500 ppm drift for 10 simulated minutes: fill within target ±2 ms, zero under/overruns.
#[test]
fn drift_500ppm_ten_minutes() {
    for (cp, rp) in [(500.0, 0.0), (0.0, 500.0), (-250.0, 250.0)] {
        let cfg = SimConfig {
            capture_ppm: cp,
            render_ppm: rp,
            duration_s: 600.0,
            render_period_ms: 3.0,
            ..Default::default()
        };
        let s = run(&cfg);
        let a = s.adapter;
        eprintln!("{cp}/{rp}: {a:?}");
        assert_eq!(a.underruns, 0, "{cp}/{rp}: {a:?}");
        assert_eq!(a.overruns, 0, "{cp}/{rp}: {a:?}");
        // The instantaneous fill saw-tooths by one capture period as 10 ms blocks arrive; the
        // controlled (smoothed) fill must stay within target ±2 ms.
        assert!(
            a.ctl_min_fill_ms >= 8.0 && a.ctl_max_fill_ms <= 12.0,
            "{cp}/{rp}: {a:?}"
        );
    }
}

#[test]
fn jitter_and_odd_periods() {
    let cfg = SimConfig {
        capture_ppm: 120.0,
        render_ppm: -80.0,
        capture_period_ms: 3.0,
        render_period_ms: 7.0,
        jitter_ms: 1.0,
        target_fill_ms: 15.0,
        duration_s: 120.0,
        ..Default::default()
    };
    let s = run(&cfg);
    assert_eq!(s.adapter.underruns, 0, "{:?}", s.adapter);
}

#[test]
fn format_changes_and_unplug() {
    let cfg = SimConfig {
        capture: StreamFormat {
            rate: 48_000,
            channels: 2,
        },
        render: StreamFormat {
            rate: 44_100,
            channels: 2,
        },
        duration_s: 60.0,
        target_fill_ms: 20.0,
        events: vec![
            SimEvent::CaptureFormat {
                at_s: 10.0,
                format: StreamFormat {
                    rate: 16_000,
                    channels: 1,
                },
            },
            SimEvent::CaptureFormat {
                at_s: 20.0,
                format: StreamFormat {
                    rate: 44_100,
                    channels: 2,
                },
            },
            SimEvent::Unplug {
                at_s: 30.0,
                dur_s: 3.0,
            },
            SimEvent::CaptureFormat {
                at_s: 45.0,
                format: StreamFormat {
                    rate: 8_000,
                    channels: 1,
                },
            },
        ],
        ..Default::default()
    };
    let s = run(&cfg);
    assert_eq!(s.device_changes, 4);
    // Re-priming after each change may cost at most one short read per change.
    assert!(s.adapter.underruns <= 4, "{:?}", s.adapter);
    // ~60 s of render frames at 44.1 kHz.
    assert!((s.adapter.render_frames as f64 - 60.0 * 44_100.0).abs() < 44_100.0);
}
