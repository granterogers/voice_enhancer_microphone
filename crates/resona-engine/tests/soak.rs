//! Soak test (§7.4): hours of simulated audio through the virtual backend, faster than real time,
//! with random preset switches, parameter fuzzing, device unplug/replug, sample-rate changes and
//! clock jitter. Asserts no panics, bounded memory, zero underruns at nominal load and **zero heap
//! allocations on the audio thread** after warm-up (counting global allocator).
//!
//! Duration: `RESONA_SOAK_SECONDS` (simulated seconds; default 300, nightly CI 7200).

use resona_engine::backend::{simulate, SimConfig, SimEvent, SimHooks};
use resona_engine::testsig::{voice_like, Noise};
use resona_engine::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

struct Counting;
static AUDIO_ALLOCS: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            AUDIO_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        LIVE_BYTES.fetch_add(l.size() as i64, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE_BYTES.fetch_sub(l.size() as i64, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            AUDIO_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        LIVE_BYTES.fetch_add(n as i64 - l.size() as i64, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

fn watch(on: bool) {
    WATCH.with(|w| w.set(on));
}

/// Switch to `p` and let the swap finish: the new neural stage installed (next block) and the old
/// one freed (housekeeping). In Lockstep mode `set_params` builds the stage synchronously.
fn settle(engine: &mut Engine, ctl: &Controller, p: EngineParams) {
    ctl.set_params(p);
    let x = [0.0f32; 480];
    let mut y = [0.0f32; 480];
    for _ in 0..50 {
        engine.process_block(&x, &mut y);
        ctl.housekeeping();
    }
    assert!(!ctl.is_rebuilding());
}

/// Heap in use once every swap has settled.
fn live_bytes(ctl: &Controller) -> i64 {
    ctl.housekeeping();
    LIVE_BYTES.load(Ordering::Relaxed)
}

#[test]
fn soak() {
    // Self-check: the counter must see an allocation made while watching.
    watch(true);
    let probe = std::hint::black_box(vec![1u8; 64]);
    watch(false);
    drop(probe);
    assert_eq!(
        AUDIO_ALLOCS.swap(0, Ordering::Relaxed),
        1,
        "counting allocator is not counting"
    );

    let secs: f64 = std::env::var("RESONA_SOAK_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300.0);
    let have_dfn = resona_ai::models::available(resona_ai::models::DFN3_LL);
    let start_kind = if have_dfn {
        DenoiserKind::Dfn3Ll
    } else {
        DenoiserKind::Rnnoise
    };
    let params = EngineParams {
        denoiser: start_kind,
        ..Default::default()
    };
    let (mut engine, ctl) = create(params, MlMode::Lockstep, true).unwrap();
    let ctl = Arc::new(ctl);

    // Load every model once first: its first load leaves lasting state (tract's caches), which
    // isn't a leak. The heap baseline is taken with the starting preset settled, and so is the
    // final reading, so the two compare the same configuration whatever the fuzzer picked last.
    let mut kinds = vec![DenoiserKind::Rnnoise, DenoiserKind::Off];
    if have_dfn {
        kinds.extend([DenoiserKind::Dfn3, DenoiserKind::Dfn3Ll]);
    }
    for kind in kinds {
        settle(
            &mut engine,
            &ctl,
            EngineParams {
                denoiser: kind,
                ..params
            },
        );
    }
    settle(&mut engine, &ctl, params);
    let base_bytes = live_bytes(&ctl);

    // Device events every few minutes: unplug/replug and 48k → 16k (Bluetooth) → 44.1k changes.
    let mut events = Vec::new();
    let mut t = 45.0;
    let mut k = 0;
    while t < secs - 10.0 {
        events.push(match k % 4 {
            0 => SimEvent::Unplug {
                at_s: t,
                dur_s: 2.0,
            },
            1 => SimEvent::CaptureFormat {
                at_s: t,
                format: StreamFormat {
                    rate: 16_000,
                    channels: 1,
                },
            },
            2 => SimEvent::CaptureFormat {
                at_s: t,
                format: StreamFormat {
                    rate: 44_100,
                    channels: 2,
                },
            },
            _ => SimEvent::CaptureFormat {
                at_s: t,
                format: StreamFormat {
                    rate: 48_000,
                    channels: 1,
                },
            },
        });
        t += 150.0;
        k += 1;
    }
    let n_events = events.len() as u64;
    let cfg = SimConfig {
        capture: StreamFormat {
            rate: 48_000,
            channels: 1,
        },
        render: StreamFormat {
            rate: 48_000,
            channels: 2,
        },
        capture_ppm: 180.0,
        render_ppm: -120.0,
        capture_period_ms: 10.0,
        render_period_ms: 10.0,
        jitter_ms: 2.0,
        duration_s: secs,
        target_fill_ms: 15.0,
        events,
        seed: 42,
    };

    // UI thread: fuzz parameters and switch presets while audio runs.
    let sim_time = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let fuzzer = {
        let ctl = ctl.clone();
        let sim_time = sim_time.clone();
        let done = done.clone();
        std::thread::spawn(move || {
            use rand::{Rng, SeedableRng};
            let mut rng = rand::rngs::StdRng::seed_from_u64(7);
            let presets = builtin_presets();
            let mut last = 0;
            let mut switches = 0;
            while !done.load(Ordering::Acquire) {
                let now = sim_time.load(Ordering::Relaxed);
                if now >= last + 5 {
                    last = now;
                    let mut p = presets[rng.gen_range(0..presets.len())].params;
                    if !have_dfn && matches!(p.denoiser, DenoiserKind::Dfn3 | DenoiserKind::Dfn3Ll)
                    {
                        p.denoiser = DenoiserKind::Rnnoise;
                    }
                    p.input_trim_db = rng.gen_range(-6.0..6.0);
                    p.atten_limit_db = rng.gen_range(10.0..100.0);
                    p.gate.hold_ms = rng.gen_range(100.0..1500.0);
                    p.eq.presence_db = rng.gen_range(-6.0..6.0);
                    p.comp.ratio = rng.gen_range(1.0..8.0);
                    p.bypass_all = rng.gen_bool(0.05);
                    ctl.set_params(p);
                    ctl.set_manual_mute(rng.gen_bool(0.1));
                    switches += 1;
                }
                ctl.housekeeping();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            switches
        })
    };

    let stop = AtomicBool::new(false);
    let mut noise = Noise::new(9);
    let mut src = |b: &mut [f32], f: StreamFormat, t0: f64| {
        let ch = f.channels as usize;
        for (i, fr) in b.chunks_mut(ch).enumerate() {
            let t = t0 + i as f64 / f.rate as f64;
            let v = voice_like(t) as f32 + noise.white() * 0.01;
            fr.iter_mut().for_each(|s| *s = v);
        }
    };
    let mut sink = |_b: &[f32], _f: StreamFormat| {};
    // Warm-up before watching the audio thread for allocations: 20 s, or a quarter of a short run.
    let warm_s = (secs / 4.0).min(20.0);
    let in_change = Cell::new(false);
    let st = sim_time.clone();
    let mut hooks = SimHooks {
        on_capture: Some(Box::new(|_ad: &mut StreamAdapter, now: f64| {
            st.store(now as u64, Ordering::Relaxed);
            if now > warm_s && !in_change.get() {
                watch(true);
            }
        })),
        on_device_change: Some(Box::new(|begin: bool| {
            // Real backends rebuild streams off the audio thread: don't count these.
            in_change.set(begin);
            watch(false);
        })),
    };
    let stats = simulate(&cfg, &mut engine, &mut src, &mut sink, &mut hooks, &stop);
    watch(false);
    drop(hooks);
    done.store(true, Ordering::Release);
    let switches = fuzzer.join().unwrap();
    let audio_allocs = AUDIO_ALLOCS.load(Ordering::Relaxed);
    settle(&mut engine, &ctl, params);
    let growth = live_bytes(&ctl) - base_bytes;
    eprintln!(
        "soak: {secs} s simulated, {} blocks, {switches} preset switches, {} device events, \
         underruns {}, overruns {}, audio-thread allocations {audio_allocs}, heap growth {} KiB, late ML blocks {}",
        stats.adapter.blocks,
        stats.device_changes,
        stats.adapter.underruns,
        stats.adapter.overruns,
        growth / 1024,
        engine.late_blocks()
    );
    assert_eq!(audio_allocs, 0, "audio thread allocated after warm-up");
    assert!(
        stats.adapter.underruns <= n_events,
        "underruns {:?}",
        stats.adapter
    );
    // Same configuration before and after, every model loaded beforehand: what's left is a leak.
    assert!(growth < 32 * 1024 * 1024, "heap grew by {growth} bytes");
    assert!(switches > 0);
}
