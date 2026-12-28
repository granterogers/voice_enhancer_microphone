//! "Only my voice": tell the user's voice from other voices (a video, the TV, people nearby) and
//! keep the gate shut for the others.
//!
//! The engine hands every 10 ms block of *denoised* audio (decimated to 16 kHz) and its VAD
//! probability to a [`Scorer`]: on a background thread in the app, on the calling thread offline.
//! The scorer collects the speech of the current stretch of talking and, from half a second of
//! it, scores it against the user's voiceprint every 250 ms (cosine similarity of CAM++ speaker
//! embeddings over the newest second of speech). The audio thread turns those scores into a
//! verdict with [`VoicePolicy`] and passes "not the user" to the gate as a veto.
//!
//! Voiceprints are learned the same way: while enrolment is on (calibration's talking step, a
//! voice check), speech blocks are kept and embedded when it ends.

use resona_ai::speaker::{self, Embedding, SpeakerEmbedder, EMB_DIM, SPK_RATE};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Samples per 10 ms block at 16 kHz.
pub const VID_BLOCK: usize = 160;
/// A block counts as speech from this VAD probability.
const SPEECH_P: f32 = 0.5;
/// First score of a stretch of talking after this much speech…
const FIRST_SCORE: usize = SPK_RATE / 2;
/// …then one every 25 blocks of speech (250 ms).
const SCORE_EVERY: u32 = 25;
/// Scored window: the newest second of speech.
const WINDOW: usize = SPK_RATE;
/// A stretch of talking ends after 400 ms without speech.
const SEGMENT_GAP: u32 = 40;
/// Enrolment keeps at most 40 s of speech and needs at least 2.5 s.
const ENROL_MAX: usize = 40 * SPK_RATE;
pub const ENROL_MIN_SECS: f32 = 2.5;
/// Offline (deterministic) scoring: a score becomes visible this many blocks after its last
/// block, about what the background thread takes (one embedding ≈ 15–60 ms).
pub const SYNC_DELAY_BLOCKS: u64 = 6;

/// One block for the scorer.
#[derive(Clone, Copy)]
pub struct VidBlock {
    /// Engine block counter.
    pub seq: u64,
    pub pcm: [f32; VID_BLOCK],
    pub vad: f32,
}

/// A score of the newest speech against the voiceprint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    /// Engine block counter of the newest block scored.
    pub seq: u64,
    pub sim: f32,
    /// Seconds of speech in the window (0.5–1.0).
    pub secs: f32,
}

/// A learned voice.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Voiceprint {
    /// Unit-length CAM++ embedding (512 numbers; it can't be turned back into audio).
    pub emb: Vec<f32>,
    /// How well one-second pieces of the enrolment match the whole: mean and 10th percentile.
    /// They set how strict the verdicts are for this voice and mic.
    pub self_mean: f32,
    pub self_low: f32,
    /// Seconds of speech it was learned from.
    pub speech_secs: f32,
}

impl Voiceprint {
    fn embedding(&self) -> Option<Embedding> {
        (self.emb.len() == EMB_DIM).then(|| {
            let mut e = [0.0; EMB_DIM];
            e.copy_from_slice(&self.emb);
            e
        })
    }

    /// Thresholds for this voice. Measured on 22 voices: one-second windows of the same voice
    /// score 0.46–0.68 at their 2nd percentile, other voices about 0.2 on average and 0.36–0.57
    /// at their 99th; half-second windows overlap (same voice 0.30–0.48 at 2 %), so they only
    /// count when clear. A voice whose own pieces match it less well than usual (a noisy room,
    /// a phone-line mic) gets thresholds lowered by the difference, so the user isn't shut out.
    pub fn thresholds(&self) -> Thresholds {
        let d = (0.62 - self.self_low).clamp(0.0, 0.2);
        Thresholds {
            hi: 0.50 - d,
            lo: 0.42 - d,
            hi_half: 0.45 - d,
            lo_half: 0.25 - d,
        }
    }

    /// Merge with a newer enrolment of the same voice on the same mic (weighted by speech, the
    /// older one counting for at most 30 s).
    pub fn merged(&self, newer: &Voiceprint) -> Voiceprint {
        let wo = self.speech_secs.min(30.0);
        let wn = newer.speech_secs;
        let mut emb: Vec<f32> = self
            .emb
            .iter()
            .zip(&newer.emb)
            .map(|(a, b)| a * wo + b * wn)
            .collect();
        speaker::normalise(&mut emb);
        Voiceprint {
            emb,
            self_mean: (self.self_mean * wo + newer.self_mean * wn) / (wo + wn),
            self_low: self.self_low.min(newer.self_low),
            speech_secs: (self.speech_secs + wn).min(120.0),
        }
    }
}

/// "The user" from `hi`, "someone else" below `lo` on one second of speech; `*_half` on half a
/// second; in between, interpolated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    pub hi: f32,
    pub lo: f32,
    pub hi_half: f32,
    pub lo_half: f32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            hi: 0.50,
            lo: 0.42,
            hi_half: 0.45,
            lo_half: 0.25,
        }
    }
}

impl Thresholds {
    /// (hi, lo) for a window of `secs` seconds of speech.
    pub fn for_secs(self, secs: f32) -> (f32, f32) {
        let k = ((secs - 0.5) / 0.5).clamp(0.0, 1.0);
        (
            self.hi_half + k * (self.hi - self.hi_half),
            self.lo_half + k * (self.lo - self.lo_half),
        )
    }
}

/// What enrolment produced.
#[derive(Clone, Debug, PartialEq)]
pub enum Enrolled {
    Learned(Voiceprint),
    TooShort { speech_secs: f32 },
}

/// The scoring core: no threads, used by the background thread and offline.
pub struct Scorer {
    emb: Option<SpeakerEmbedder>,
    print: Option<Embedding>,
    /// Ring of the newest second of speech in this stretch of talking.
    seg: Vec<f32>,
    seg_pos: usize,
    seg_speech: usize,
    gap: u32,
    since_score: u32,
    enrolling: bool,
    enrol: Vec<f32>,
    window: Vec<f32>,
}

impl Scorer {
    /// Loads the model (≈1 s, ≈30 MB).
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self::with_embedder(Some(SpeakerEmbedder::new()?)))
    }

    fn with_embedder(emb: Option<SpeakerEmbedder>) -> Self {
        Self {
            emb,
            print: None,
            seg: vec![0.0; WINDOW],
            seg_pos: 0,
            seg_speech: 0,
            gap: SEGMENT_GAP,
            since_score: 0,
            enrolling: false,
            enrol: Vec::new(),
            window: vec![0.0; WINDOW],
        }
    }

    pub fn set_print(&mut self, p: Option<&Voiceprint>) {
        self.print = p.and_then(Voiceprint::embedding);
    }

    /// Start or stop enrolment; stopping returns the result.
    pub fn set_enrolling(&mut self, on: bool) -> Option<Enrolled> {
        if on == self.enrolling {
            return None;
        }
        self.enrolling = on;
        if on {
            self.enrol.clear();
            self.enrol.reserve(ENROL_MAX);
            return None;
        }
        let pcm = std::mem::take(&mut self.enrol);
        Some(self.learn(&pcm))
    }

    /// Learn a voiceprint from speech (16 kHz, pauses already removed).
    pub fn learn(&mut self, pcm: &[f32]) -> Enrolled {
        let speech_secs = pcm.len() as f32 / SPK_RATE as f32;
        let Some(emb) = self.emb.as_mut() else {
            return Enrolled::TooShort { speech_secs };
        };
        if speech_secs < ENROL_MIN_SECS {
            return Enrolled::TooShort { speech_secs };
        }
        let Ok(e) = emb.embed(pcm) else {
            return Enrolled::TooShort { speech_secs };
        };
        let mut sims: Vec<f32> = pcm
            .chunks_exact(WINDOW)
            .filter_map(|c| emb.embed(c).ok())
            .map(|c| speaker::similarity(&c, &e))
            .collect();
        if sims.is_empty() {
            sims.push(0.7);
        }
        sims.sort_by(f32::total_cmp);
        let self_mean = sims.iter().sum::<f32>() / sims.len() as f32;
        let self_low = sims[sims.len() / 10];
        Enrolled::Learned(Voiceprint {
            emb: e.to_vec(),
            self_mean,
            self_low,
            speech_secs,
        })
    }

    /// Feed one block; returns a score when one is due.
    pub fn push(&mut self, b: &VidBlock) -> Option<Score> {
        let speech = b.vad >= SPEECH_P;
        if self.enrolling && speech && self.enrol.len() + VID_BLOCK <= ENROL_MAX {
            self.enrol.extend_from_slice(&b.pcm);
        }
        if !speech {
            self.gap = self.gap.saturating_add(1);
            if self.gap >= SEGMENT_GAP {
                self.seg_speech = 0;
                self.since_score = 0;
            }
            return None;
        }
        self.gap = 0;
        for &x in &b.pcm {
            self.seg[self.seg_pos] = x;
            self.seg_pos = (self.seg_pos + 1) % WINDOW;
        }
        self.seg_speech += VID_BLOCK;
        self.since_score += 1;
        let first = self.seg_speech >= FIRST_SCORE && self.seg_speech < FIRST_SCORE + VID_BLOCK;
        let due = first || (self.seg_speech > FIRST_SCORE && self.since_score >= SCORE_EVERY);
        if !due {
            return None;
        }
        self.since_score = 0;
        let print = self.print?;
        let n = self.seg_speech.min(WINDOW);
        for (i, w) in self.window[..n].iter_mut().enumerate() {
            *w = self.seg[(self.seg_pos + WINDOW - n + i) % WINDOW];
        }
        let emb = self.emb.as_mut()?;
        let e = emb.embed(&self.window[..n]).ok()?;
        Some(Score {
            seq: b.seq,
            sim: speaker::similarity(&e, &print),
            secs: n as f32 / SPK_RATE as f32,
        })
    }
}

/// Verdicts from scores, on the audio thread (no allocation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No recent score: the gate works as usual.
    Unknown,
    Me,
    Other,
}

/// A verdict lasts this long after the last score that supported it (3 s): a video's voice
/// pausing for breath is still kept out when it resumes, and the user's pauses keep their voice.
const VERDICT_BLOCKS: u64 = 300;

#[derive(Clone, Copy, Debug)]
pub struct VoicePolicy {
    verdict: Verdict,
    until: u64,
    low_streak: u32,
}

impl Default for VoicePolicy {
    fn default() -> Self {
        Self {
            verdict: Verdict::Unknown,
            until: 0,
            low_streak: 0,
        }
    }
}

impl VoicePolicy {
    pub fn on_score(&mut self, now: u64, s: Score, th: Thresholds) {
        let (hi, lo) = th.for_secs(s.secs);
        if s.sim >= hi {
            self.verdict = Verdict::Me;
            self.until = now + VERDICT_BLOCKS;
            self.low_streak = 0;
        } else if s.sim < lo {
            self.low_streak += 1;
            // Mid-sentence, the user is taken for someone else only on two low scores in a
            // row: one odd second of their own voice mustn't cut them off.
            if self.verdict != Verdict::Me || self.low_streak >= 2 || s.secs < 0.9 {
                self.verdict = Verdict::Other;
                self.until = now + VERDICT_BLOCKS;
            }
        } else {
            self.low_streak = 0;
        }
    }

    pub fn verdict(&self, now: u64) -> Verdict {
        if now >= self.until {
            Verdict::Unknown
        } else {
            self.verdict
        }
    }

    /// Keep the gate shut.
    pub fn veto(&self, now: u64) -> bool {
        self.verdict(now) == Verdict::Other
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Voice ID state shared between the engine, its controller and the scoring thread.
pub struct VidShared {
    /// The user's toggle is on and a voiceprint for this mic is loaded.
    pub active: AtomicBool,
    pub enrolling: AtomicBool,
    /// Calibration's talking step learns the voice too (the app turns this on; offline tools
    /// leave it off so they don't load the model for nothing).
    pub learn_on_calibration: AtomicBool,
    /// 0 = not loaded yet, 1 = model ready, 2 = model missing.
    pub model: AtomicU8,
    /// Verdict now (0 unknown, 1 me, 2 other), for the UI.
    pub verdict: AtomicU8,
    pub last_sim: AtomicU32,
    print: Mutex<Option<Voiceprint>>,
    print_gen: AtomicU64,
    learned: Mutex<Option<Enrolled>>,
    learned_gen: AtomicU64,
    /// The loaded voiceprint's thresholds (f32 bits), read by the audio thread.
    th: [AtomicU32; 4],
}

impl Default for VidShared {
    fn default() -> Self {
        Self {
            active: AtomicBool::new(false),
            enrolling: AtomicBool::new(false),
            learn_on_calibration: AtomicBool::new(false),
            model: AtomicU8::new(0),
            verdict: AtomicU8::new(0),
            last_sim: AtomicU32::new(f32::NAN.to_bits()),
            print: Mutex::new(None),
            print_gen: AtomicU64::new(0),
            learned: Mutex::new(None),
            learned_gen: AtomicU64::new(0),
            th: [
                AtomicU32::new(0.50f32.to_bits()),
                AtomicU32::new(0.42f32.to_bits()),
                AtomicU32::new(0.45f32.to_bits()),
                AtomicU32::new(0.25f32.to_bits()),
            ],
        }
    }
}

impl VidShared {
    /// Set (or clear) the voiceprint in use.
    pub fn set_print(&self, p: Option<Voiceprint>) {
        if let Some(t) = p.as_ref().map(Voiceprint::thresholds) {
            for (a, v) in self.th.iter().zip([t.hi, t.lo, t.hi_half, t.lo_half]) {
                a.store(v.to_bits(), Ordering::Release);
            }
        }
        *self.print.lock().unwrap() = p;
        self.print_gen.fetch_add(1, Ordering::AcqRel);
    }

    /// Thresholds of the loaded voiceprint (lock-free).
    pub fn thresholds(&self) -> Thresholds {
        let v = |i: usize| f32::from_bits(self.th[i].load(Ordering::Acquire));
        Thresholds {
            hi: v(0),
            lo: v(1),
            hi_half: v(2),
            lo_half: v(3),
        }
    }

    /// The newest enrolment result and its generation (0 = none yet).
    pub fn learned(&self) -> (u64, Option<Enrolled>) {
        (
            self.learned_gen.load(Ordering::Acquire),
            self.learned.lock().unwrap().clone(),
        )
    }

    fn publish_learned(&self, e: Enrolled) {
        *self.learned.lock().unwrap() = Some(e);
        self.learned_gen.fetch_add(1, Ordering::AcqRel);
    }
}

fn load_scorer(shared: &VidShared) -> Scorer {
    match Scorer::new() {
        Ok(s) => {
            shared.model.store(1, Ordering::Release);
            s
        }
        Err(e) => {
            log::warn!("voice ID unavailable: {e:#}");
            shared.model.store(2, Ordering::Release);
            Scorer::with_embedder(None)
        }
    }
}

/// The engine's end: scoring on a background thread (live) or in-line (offline).
pub enum VoiceId {
    Thread {
        blocks: rtrb::Producer<VidBlock>,
        scores: rtrb::Consumer<Score>,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    },
    Sync {
        scorer: Option<Box<Scorer>>,
        print_gen: u64,
        pending: [Option<Score>; 4],
    },
}

impl Drop for VoiceId {
    fn drop(&mut self) {
        if let VoiceId::Thread { stop, handle, .. } = self {
            stop.store(true, Ordering::Release);
            if let Some(h) = handle.take() {
                let _ = h.join();
            }
        }
    }
}

impl VoiceId {
    /// Live: a background thread that loads the model itself (no delay here).
    pub fn spawn(shared: Arc<VidShared>) -> Self {
        let (btx, mut brx) = rtrb::RingBuffer::<VidBlock>::new(256);
        let (mut stx, srx) = rtrb::RingBuffer::<Score>::new(32);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handle = std::thread::Builder::new()
            .name("resona-voiceid".into())
            .spawn(move || {
                resona_dsp::util::enable_flush_to_zero();
                // The model (≈30 MB) loads the first time it's needed.
                let mut scorer: Option<Scorer> = None;
                let mut gen = u64::MAX;
                while !stop2.load(Ordering::Acquire) {
                    let needed = shared.active.load(Ordering::Acquire)
                        || shared.enrolling.load(Ordering::Acquire);
                    if scorer.is_none() && needed {
                        scorer = Some(load_scorer(&shared));
                    }
                    let Some(sc) = scorer.as_mut() else {
                        // Not needed yet: drop anything queued and wait.
                        while brx.pop().is_ok() {}
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    };
                    let g = shared.print_gen.load(Ordering::Acquire);
                    if g != gen {
                        gen = g;
                        sc.set_print(shared.print.lock().unwrap().as_ref());
                    }
                    if let Some(e) = sc.set_enrolling(shared.enrolling.load(Ordering::Acquire)) {
                        shared.publish_learned(e);
                    }
                    let mut worked = false;
                    while let Ok(b) = brx.pop() {
                        worked = true;
                        if let Some(s) = sc.push(&b) {
                            shared.last_sim.store(s.sim.to_bits(), Ordering::Relaxed);
                            let _ = stx.push(s);
                        }
                    }
                    if !worked {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            })
            .expect("spawn voice ID thread");
        VoiceId::Thread {
            blocks: btx,
            scores: srx,
            stop,
            handle: Some(handle),
        }
    }

    /// Offline: deterministic, on the calling thread; the model loads on first use.
    pub fn sync() -> Self {
        VoiceId::Sync {
            scorer: None,
            print_gen: u64::MAX,
            pending: [None; 4],
        }
    }

    /// Feed a block; returns the scores that have become visible by block `now`. Live: real-time
    /// safe (a ring push and pops). Offline: may load the model and run it.
    pub fn exchange(&mut self, b: &VidBlock, shared: &VidShared, out: &mut [Option<Score>; 4]) {
        *out = [None; 4];
        match self {
            VoiceId::Thread { blocks, scores, .. } => {
                let _ = blocks.push(*b);
                for o in out.iter_mut() {
                    match scores.pop() {
                        Ok(s) => *o = Some(s),
                        Err(_) => break,
                    }
                }
            }
            VoiceId::Sync {
                scorer,
                print_gen,
                pending,
            } => {
                if scorer.is_none() {
                    *scorer = Some(Box::new(load_scorer(shared)));
                }
                let sc = scorer.as_mut().unwrap();
                let g = shared.print_gen.load(Ordering::Acquire);
                if g != *print_gen {
                    *print_gen = g;
                    sc.set_print(shared.print.lock().unwrap().as_ref());
                }
                if let Some(e) = sc.set_enrolling(shared.enrolling.load(Ordering::Acquire)) {
                    shared.publish_learned(e);
                }
                if let Some(s) = sc.push(b) {
                    shared.last_sim.store(s.sim.to_bits(), Ordering::Relaxed);
                    if let Some(slot) = pending.iter_mut().find(|p| p.is_none()) {
                        *slot = Some(s);
                    }
                }
                let mut k = 0;
                for p in pending.iter_mut() {
                    if let Some(s) = *p {
                        if b.seq >= s.seq + SYNC_DELAY_BLOCKS {
                            out[k] = Some(s);
                            k += 1;
                            *p = None;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(seq: u64, sim: f32, secs: f32) -> Score {
        Score { seq, sim, secs }
    }
    const TH: Thresholds = Thresholds {
        hi: 0.50,
        lo: 0.42,
        hi_half: 0.45,
        lo_half: 0.25,
    };

    #[test]
    fn another_voice_is_kept_out_for_a_while_and_the_user_comes_back_at_once() {
        let mut p = VoicePolicy::default();
        assert!(!p.veto(0));
        p.on_score(100, score(100, 0.1, 0.5), TH);
        assert!(p.veto(101));
        // Still kept out through a pause shorter than 3 s…
        assert!(p.veto(399));
        // …and forgotten after it.
        assert!(!p.veto(400));
        p.on_score(500, score(500, 0.1, 1.0), TH);
        p.on_score(520, score(520, 0.8, 1.0), TH);
        assert_eq!(p.verdict(521), Verdict::Me);
        assert!(!p.veto(521));
    }

    #[test]
    fn one_odd_second_mid_sentence_does_not_cut_the_user() {
        let mut p = VoicePolicy::default();
        p.on_score(10, score(10, 0.7, 1.0), TH);
        p.on_score(35, score(35, 0.3, 1.0), TH);
        assert!(!p.veto(36), "one low score while talking is ignored");
        p.on_score(60, score(60, 0.2, 1.0), TH);
        assert!(p.veto(61), "two in a row: someone else has taken over");
    }

    #[test]
    fn half_a_second_counts_only_when_clear() {
        assert_eq!(TH.for_secs(1.0), (0.50, 0.42));
        assert_eq!(TH.for_secs(0.5), (0.45, 0.25));
        let (hi, lo) = TH.for_secs(0.75);
        assert!((hi - 0.475).abs() < 1e-6 && (lo - 0.335).abs() < 1e-6);
        let mut p = VoicePolicy::default();
        p.on_score(10, score(10, 0.35, 0.5), TH);
        assert_eq!(
            p.verdict(11),
            Verdict::Unknown,
            "0.35 on half a second: can't tell"
        );
        p.on_score(35, score(35, 0.2, 0.5), TH);
        assert_eq!(p.verdict(36), Verdict::Other);
    }

    #[test]
    fn thresholds_drop_for_a_voice_that_matches_itself_less_well() {
        let vp = |low| Voiceprint {
            emb: vec![0.0; EMB_DIM],
            self_mean: 0.7,
            self_low: low,
            speech_secs: 5.0,
        };
        assert_eq!(vp(0.75).thresholds(), TH);
        assert!((vp(0.52).thresholds().hi - 0.40).abs() < 1e-6);
        assert!((vp(0.1).thresholds().lo_half - 0.05).abs() < 1e-6);
    }

    #[test]
    fn scores_start_after_half_a_second_of_speech_then_every_250_ms() {
        // Without a model nothing is scored, but the timing logic is the same: count due points.
        let mut s = Scorer::with_embedder(None);
        let mut due = Vec::new();
        for i in 0..200u64 {
            let b = VidBlock {
                seq: i,
                pcm: [0.0; VID_BLOCK],
                vad: if (60..70).contains(&i) { 0.1 } else { 0.9 },
            };
            let before = s.since_score;
            let _ = s.push(&b);
            if s.since_score == 0 && before > 0 && b.vad >= SPEECH_P {
                due.push(i);
            }
        }
        // Speech 0..60 (first score at 50 blocks), a 100 ms pause doesn't end the stretch,
        // then every 25 speech blocks.
        assert_eq!(due.first(), Some(&49));
        assert!(due.windows(2).all(|w| w[1] - w[0] >= 25));
    }
}
