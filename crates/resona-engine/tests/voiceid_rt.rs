//! "Only my voice" in the live configuration: scoring on its background thread, the audio thread
//! only pushes blocks and reads verdicts — no heap allocation on the audio thread (counting
//! allocator). What the verdicts do is measured by `resona-cli eval` (voice-ID scene).

use resona_engine::testsig::voice_like;
use resona_engine::voiceid::Voiceprint;
use resona_engine::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct Counting;
static AUDIO_ALLOCS: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            AUDIO_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            AUDIO_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn live_voice_id_never_allocates_on_the_audio_thread() {
    if !resona_ai::models::available(resona_ai::models::CAMPP) {
        eprintln!("speaker model not available (models/fetch.sh): skipped");
        return;
    }
    let (mut engine, ctl) = create(EngineParams::default(), MlMode::Worker, true).unwrap();
    engine.prepare_thread();
    // A voiceprint no real voice matches (all weight on one dimension).
    let mut emb = vec![0.0f32; resona_ai::speaker::EMB_DIM];
    emb[0] = 1.0;
    ctl.set_voiceprint(Some(Voiceprint {
        emb,
        self_mean: 0.7,
        self_low: 0.7,
        speech_secs: 5.0,
    }));
    let mut y = [0.0f32; 480];
    let block = |b: usize| -> [f32; 480] {
        let mut x = [0.0f32; 480];
        for (i, v) in x.iter_mut().enumerate() {
            let t = (b * 480 + i) as f64 / 48_000.0;
            // 1 s of quiet, then speech-like sound.
            *v = if t > 1.0 {
                voice_like(t) as f32 * 0.3
            } else {
                0.0
            };
        }
        x
    };
    // Warm-up: the scoring thread loads the model meanwhile (blocks are dropped until then).
    let vid = ctl.voice_id().clone();
    let t0 = std::time::Instant::now();
    while vid.model.load(Ordering::Relaxed) == 0 && t0.elapsed().as_secs() < 20 {
        engine.process_block(&[0.0; 480], &mut y);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Then 6 s in real time (verdicts expire in audio time): 1 s quiet, 5 s of the voice.
    AUDIO_ALLOCS.store(0, Ordering::Relaxed);
    for b in 0..600 {
        let x = block(b);
        let t = std::time::Instant::now();
        watch(true);
        engine.process_block(&x, &mut y);
        watch(false);
        std::thread::sleep(std::time::Duration::from_millis(10).saturating_sub(t.elapsed()));
    }
    assert_eq!(
        AUDIO_ALLOCS.load(Ordering::Relaxed),
        0,
        "the audio thread allocated with voice ID on"
    );
    assert_eq!(vid.model.load(Ordering::Relaxed), 1, "model loaded");
    // The scoring thread scored the voice (what it decided is the eval's business: this
    // synthetic voice only trips the VAD in bursts).
    let sim = f32::from_bits(vid.last_sim.load(Ordering::Relaxed));
    assert!(sim.is_finite(), "no score was produced");
    eprintln!(
        "last score {sim:.2}, vetoes {}, openings {}",
        engine.gate_voice_vetoes(),
        engine.gate_openings()
    );
}

fn watch(on: bool) {
    WATCH.with(|w| w.set(on));
}
