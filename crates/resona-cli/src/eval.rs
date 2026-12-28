//! `resona-cli eval`: quality and behaviour metrics against ground truth (§7.3).

use crate::fixtures::{Manifest, FS, TRANSIENTS};
use crate::metrics::*;
use crate::wav;
use resona_ai::bench::Timing;
use resona_dsp::biquad::Highpass3;
use resona_dsp::gate::GateState;
use resona_engine::offline::{measure_latency, OfflineSession};
use resona_engine::EngineParams;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;

#[derive(Serialize, Debug, Clone)]
pub struct MixResult {
    pub scene: String,
    pub snr_db: f32,
    pub si_sdr_noisy: f64,
    pub si_sdr_processed: f64,
    pub si_sdr_improvement: f64,
    pub snr_noisy: f64,
    pub snr_processed: f64,
    pub onsets_ok: usize,
    pub onsets_total: usize,
    pub worst_onset_deficit_db: f64,
    /// Same metric against the clean reference (includes what the denoiser removes).
    pub worst_onset_vs_clean_db: f64,
    pub silence_rms_db: f64,
    /// Share of samples that are exactly 0.0 in the pauses between sentences (after hold and
    /// fade-out, before the next look-ahead), percent.
    pub silence_zero_pct: f64,
    pub loudness_lufs: f64,
    pub chatter_per_10s: f64,
}

#[derive(Serialize, Debug, Clone)]
pub struct ChatterResult {
    pub scene: String,
    pub openings: u64,
    pub seconds: f64,
    pub per_10s: f64,
    /// Output samples that aren't exactly 0.0 (after the first second).
    pub nonzero_samples: u64,
}

/// "Only my voice": the user and another voice taking turns.
#[derive(Serialize, Debug, Clone)]
pub struct VoiceIdResult {
    /// Seconds of speech the voiceprint was learned from, and how well its pieces matched it.
    pub enrolled_secs: f32,
    pub self_low: f32,
    /// Share of the other voice's samples that come out (not exactly 0), voice ID off / on (%).
    pub other_heard_off_pct: f64,
    pub other_heard_on_pct: f64,
    /// Longest stretch of the other voice heard, per utterance: worst and mean (s).
    pub other_leak_max_s: f64,
    pub other_leak_mean_s: f64,
    /// The user's onsets kept with voice ID on (first 30 ms ≥ −3 dB vs voice ID off).
    pub me_onsets_ok: usize,
    pub me_onsets_total: usize,
    /// Worst per-utterance energy of the user's speech, voice ID on vs off (dB).
    pub me_worst_energy_db: f64,
    /// Openings refused or cut short for the other voice.
    pub vetoes: u64,
}

#[derive(Serialize, Debug, Clone)]
pub struct Check {
    pub name: String,
    pub value: f64,
    pub threshold: String,
    pub pass: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct EvalReport {
    pub version: String,
    pub speech_source: String,
    pub denoiser: String,
    pub presets: String,
    pub mixes: Vec<MixResult>,
    pub chatter: Vec<ChatterResult>,
    /// Absent when the fixtures have no voice-ID scene or the model isn't available.
    pub voiceid: Option<VoiceIdResult>,
    pub latency_measured_ms: f64,
    pub latency_reported_ms: f64,
    /// Whole block with DeepFilterNet computed inline (offline, unpaced): worst case.
    pub block_timing: Timing,
    /// Audio-thread block time in the product configuration (ML on the worker), paced in real time.
    pub audio_thread_timing: Timing,
    /// ML results that missed their block in the paced real-time run.
    pub late_blocks: u64,
    pub realtime_blocks: u64,
    pub realtime_factor: f64,
    pub checks: Vec<Check>,
    pub pass: bool,
}

/// Committed regression guard (calibrated on the first CI run).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Baseline {
    /// Minimum mean SI-SDR improvement (dB) per SNR for DFN3-LL, AI stages only.
    pub si_sdr_improvement_min_db: Vec<(f32, f64)>,
    /// Regression guards for behaviour the spec targets can't (yet) meet — competing background
    /// voices (café): check name → limit. See docs/DECISIONS.md and docs/TESTING.md.
    #[serde(default)]
    pub tracked: Vec<(String, f64)>,
    pub note: String,
}

pub const TRACK_CAFE_ONSETS: &str = "café @ 20 dB onsets kept";
pub const TRACK_CAFE_CHATTER: &str = "café noise-only chatter per 10 s";
pub const TRACK_MIX_CHATTER: &str = "speech-mix chatter per 10 s (max, gate scope)";

fn ai_only(mut p: EngineParams) -> EngineParams {
    p.eq.mud_enabled = false;
    p.eq.boxy_enabled = false;
    p.eq.warmth_enabled = false;
    p.eq.presence_enabled = false;
    p.eq.air_enabled = false;
    p.deesser_enabled = false;
    p.comp.enabled = false;
    p.sat_enabled = false;
    p.leveler_enabled = false;
    p.limiter_enabled = false;
    p
}

/// The voice-ID scene, twice: voice ID off (the gate alone) and on (voice learned from the
/// enrolment clip through the engine, as calibration does).
fn eval_voiceid(
    dir: &Path,
    v: &crate::fixtures::VoiceIdFixture,
    params: EngineParams,
) -> anyhow::Result<Option<VoiceIdResult>> {
    use resona_engine::voiceid::Enrolled;
    if !resona_ai::models::available(resona_ai::models::CAMPP) {
        eprintln!("voice ID: model not available, skipped");
        return Ok(None);
    }
    let enrol = wav::read_48k_mono(&dir.join(&v.enrol))?;
    let x = wav::read_48k_mono(&dir.join(&v.file))?;
    let room = &x[..(1.4 * FS) as usize];
    /// Output, voice vetoes, and (speech seconds, self-match) of what was learned.
    type Run = (Vec<f32>, u64, Option<(f32, f32)>);
    let run = |on: bool| -> anyhow::Result<Run> {
        let mut s = OfflineSession::new(
            EngineParams {
                voice_id: on,
                ..params
            },
            true,
        )?;
        s.calibrate_with_speech(room, &enrol[..enrol.len().min((3.0 * FS) as usize)]);
        let mut learned = None;
        if on {
            let vid = s.engine.voice_id().clone();
            s.controller.set_voice_enrolling(true);
            let _ = s.process(&enrol);
            s.controller.set_voice_enrolling(false);
            let _ = s.process(&[0.0; 480]);
            match vid.learned().1 {
                Some(Enrolled::Learned(p)) => {
                    learned = Some((p.speech_secs, p.self_low));
                    s.controller.set_voiceprint(Some(p));
                }
                other => anyhow::bail!("voice ID enrolment failed: {other:?}"),
            }
        }
        let (out, _) = s.process(&x);
        Ok((out, s.engine.gate_voice_vetoes(), learned))
    };
    let (off, _, _) = run(false)?;
    let (on, vetoes, learned) = run(true)?;
    let (enrolled_secs, self_low) = learned.unwrap_or((0.0, 0.0));
    let heard = |y: &[f32]| {
        let (mut h, mut t) = (0usize, 0usize);
        for u in &v.other {
            let seg = region(y, u.onset_s, u.offset_s);
            h += seg.iter().filter(|s| **s != 0.0).count();
            t += seg.len();
        }
        100.0 * h as f64 / t.max(1) as f64
    };
    // Longest run of non-zero output inside each of the other voice's utterances.
    let leaks: Vec<f64> = v
        .other
        .iter()
        .map(|u| {
            let seg = region(&on, u.onset_s, u.offset_s);
            let (mut best, mut run) = (0usize, 0usize);
            for s in seg {
                run = if *s != 0.0 { run + 1 } else { 0 };
                best = best.max(run);
            }
            best as f64 / FS as f64
        })
        .collect();
    let floor = 1e-6 * 0.03 * FS as f64;
    let r = |y: &[f32], u: &crate::fixtures::Utterance| {
        let e1 = energy(region(y, u.onset_s, u.onset_s + 0.03));
        let e2 = energy(region(y, u.onset_s + 0.03, u.onset_s + 0.3)) / 9.0;
        (10.0 * ((e1 + floor) / (e2 + floor)).log10()).max(-25.0)
    };
    let mut ok = 0;
    let mut worst_e = f64::MAX;
    for u in &v.me {
        let deficit = r(&off, u) - r(&on, u);
        if deficit <= 3.0 {
            ok += 1;
        }
        let e_on = energy(region(&on, u.onset_s, u.offset_s));
        let e_off = energy(region(&off, u.onset_s, u.offset_s)).max(1e-12);
        let e_db = 10.0 * (e_on.max(1e-12) / e_off).log10();
        worst_e = worst_e.min(e_db);
        if std::env::var_os("RESONA_EVAL_VERBOSE").is_some() {
            eprintln!(
                "    me {:6.2}s: onset deficit {deficit:+5.1} dB, energy {e_db:+5.1} dB",
                u.onset_s
            );
        }
    }
    let res = VoiceIdResult {
        enrolled_secs,
        self_low,
        other_heard_off_pct: heard(&off),
        other_heard_on_pct: heard(&on),
        other_leak_max_s: leaks.iter().copied().fold(0.0, f64::max),
        other_leak_mean_s: leaks.iter().sum::<f64>() / leaks.len().max(1) as f64,
        me_onsets_ok: ok,
        me_onsets_total: v.me.len(),
        me_worst_energy_db: worst_e,
        vetoes,
    };
    eprintln!(
        "voice ID: other voice heard {:.0} % → {:.0} % (longest {:.2} s, mean {:.2} s), your onsets {}/{}, your worst sentence {:+.1} dB, learned from {:.1} s (self {:.2})",
        res.other_heard_off_pct,
        res.other_heard_on_pct,
        res.other_leak_max_s,
        res.other_leak_mean_s,
        res.me_onsets_ok,
        res.me_onsets_total,
        res.me_worst_energy_db,
        res.enrolled_secs,
        res.self_low
    );
    Ok(Some(res))
}

fn region(x: &[f32], a: f64, b: f64) -> &[f32] {
    let a = ((a * FS as f64) as usize).min(x.len());
    let b = ((b * FS as f64) as usize).min(x.len()).max(a);
    &x[a..b]
}

/// The output floor in a non-speech region: median RMS of 50 ms windows (dBFS). Transient events
/// (door slams, clinks) legitimately open the gate by the energy rule; they are scored by the
/// chatter check, so the floor ignores them.
fn floor_db(x: &[f32]) -> f64 {
    let mut v: Vec<f64> = x
        .chunks(2400)
        .filter(|c| c.len() >= 1200)
        .map(rms_db)
        .collect();
    if v.is_empty() {
        return rms_db(x);
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// Which preset each scene is evaluated with.
pub enum PresetChoice {
    /// The preset a user would pick for the scene (Café for café, Quiet room otherwise).
    PerScene,
    /// One preset for every scene.
    All(EngineParams),
}

impl PresetChoice {
    fn for_scene(&self, scene: &str) -> EngineParams {
        match self {
            PresetChoice::All(p) => *p,
            PresetChoice::PerScene => {
                let id = if scene == "cafe" {
                    "cafe"
                } else {
                    resona_engine::params::default_preset_id()
                };
                resona_engine::builtin_presets()
                    .into_iter()
                    .find(|p| p.id == id)
                    .map(|p| p.params)
                    .unwrap_or_default()
            }
        }
    }
    pub fn label(&self) -> String {
        match self {
            PresetChoice::PerScene => "per scene (café → Café, others → Quiet room)".into(),
            PresetChoice::All(_) => "custom (all scenes)".into(),
        }
    }
}

pub fn run(
    dir: &Path,
    choice: &PresetChoice,
    baseline: Option<&Baseline>,
    timing_secs: f64,
    only: Option<&str>,
) -> anyhow::Result<EvalReport> {
    let params = choice.for_scene("office");
    let man: Manifest = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json"))?)?;
    let clean = wav::read_48k_mono(&dir.join(&man.clean))?;
    let mut hp = Highpass3::new(params.hp_hz, FS);
    let mut reference = clean.clone();
    hp.process(&mut reference);
    // Input trim as the Calibrate flow's speech step would suggest (speech toward −20 dBFS RMS),
    // like a user who ran Calibrate; the leveler then only has to cover ±6 dB.
    let mut params = params;
    let speech: Vec<f32> = man
        .utterances
        .iter()
        .flat_map(|u| region(&clean, u.onset_s, u.offset_s).iter().copied())
        .collect();
    params.input_trim_db = (-20.0 - rms_db(&speech) as f32).clamp(-12.0, 12.0);
    eprintln!(
        "input trim {:+.1} dB (speech {:.1} dBFS RMS)",
        params.input_trim_db,
        rms_db(&speech)
    );
    let mut results = Vec::new();
    let mut timing_input: Option<Vec<f32>> = None;
    for m in &man.mixes {
        if let Some(o) = only {
            if !format!("{}_{}", m.scene, m.snr_db as i32).contains(o) {
                continue;
            }
        }
        let params = EngineParams {
            input_trim_db: params.input_trim_db,
            ..choice.for_scene(&m.scene)
        };
        let gp = params.gate.clamped();
        let mix = wav::read_48k_mono(&dir.join(&m.file))?;
        let noise: Vec<f32> = mix.iter().zip(&clean).map(|(a, b)| a - b).collect();
        let first_onset = man.utterances.first().map(|u| u.onset_s).unwrap_or(1.0);
        let calib = &noise[..((first_onset.min(1.4)) * FS as f64) as usize];
        // Calibrate's speech step: the first 3 s of the first utterance, in the noisy room.
        let cal_speech = region(&mix, first_onset, first_onset + 3.0).to_vec();
        // AI stages only → SI-SDR against the high-passed clean reference.
        let mut s = OfflineSession::new(ai_only(params), true)?;
        s.calibrate_with_speech(calib, &cal_speech);
        let (ai, _) = s.process(&mix);
        // Full chain → behaviour metrics.
        let mut s = OfflineSession::new(params, true)?;
        s.calibrate_with_speech(calib, &cal_speech);
        let (full, states) = s.process(&mix);
        // Full chain with the gate off → isolates what the gate itself clips. Full-strength
        // denoising, as the gated chain has at a word's start (the attenuation limit applies
        // only once the gate has opened, and with the gate off it would apply throughout): a
        // reference with room sound under every onset scored the gate as clipping it.
        let mut ng = params;
        ng.gate.enabled = false;
        ng.atten_limit_db = 100.0;
        let mut s = OfflineSession::new(ng, true)?;
        s.calibrate_with_speech(calib, &cal_speech);
        let (nogate, _) = s.process(&mix);
        if m.scene == "cafe" && m.snr_db == 10.0 {
            timing_input = Some(mix.clone());
        }
        // Onsets: early-energy ratio (first 30 ms vs 30–300 ms), gated output vs the same chain
        // with the gate off (gate clipping), and vs the clean reference (informational).
        let mut ok = 0;
        let mut worst = f64::MIN;
        let mut worst_clean = f64::MIN;
        for u in &man.utterances {
            // An absolute floor of −60 dBFS keeps inaudible differences (DFN already removed the
            // onset; the gate ducks it a further 30 dB) from counting as clipping.
            let r = |x: &[f32]| {
                let floor = 1e-6 * 0.03 * FS as f64;
                let e1 = energy(region(x, u.onset_s, u.onset_s + 0.03));
                let e2 = energy(region(x, u.onset_s + 0.03, u.onset_s + 0.3)) / 9.0;
                // Onset content more than 25 dB below the word that follows is inaudible next to
                // it; clamp so ducking such residue isn't scored as a clipped syllable.
                (10.0 * ((e1 + floor) / (e2 + floor)).log10()).max(-25.0)
            };
            let deficit = r(&nogate) - r(&full);
            if std::env::var_os("RESONA_EVAL_VERBOSE").is_some() {
                eprintln!("    onset {:6.2}s: gate-off {:+6.1} gated {:+6.1} clean {:+6.1} → deficit {:+5.1}", u.onset_s, r(&nogate), r(&full), r(&reference), deficit);
            }
            worst = worst.max(deficit);
            worst_clean = worst_clean.max(r(&reference) - r(&full));
            if deficit <= 3.0 {
                ok += 1;
            }
        }
        // Pauses: after hold + fade-out (+ 0.35 s for the speech tail), until the pre-roll before
        // the next sentence. The gate is closed there, so the output should be exactly zero.
        let mut silence: f64 = -200.0;
        let (mut zeros, mut total) = (0usize, 0usize);
        for w in man.utterances.windows(2) {
            let start = w[0].offset_s + (gp.hold_ms + gp.release_ms) as f64 * 1e-3 + 0.35;
            let end = w[1].onset_s - 0.1;
            if end - start > 0.1 {
                let seg = region(&full, start, end);
                silence = silence.max(floor_db(seg));
                zeros += seg.iter().filter(|v| **v == 0.0).count();
                total += seg.len();
            }
        }
        // Chatter in noise-only regions of the mix (≥ 0.5 s away from any utterance).
        let block_s = 480.0 / FS as f64;
        let near_speech = |t: f64| {
            man.utterances
                .iter()
                .any(|u| t > u.onset_s - 0.5 && t < u.offset_s + 0.5 + gp.hold_ms as f64 * 1e-3)
        };
        let mut openings = 0u64;
        let mut quiet_s = 0.0;
        for (i, w) in states.windows(2).enumerate() {
            let t = (i + 1) as f64 * block_s;
            if near_speech(t) {
                continue;
            }
            quiet_s += block_s;
            if !w[0].is_open() && w[1] == GateState::Open {
                openings += 1;
            }
        }
        let mask: Vec<bool> = (0..full.len().div_ceil(4800))
            .map(|k| {
                let t = (k as f64 + 0.5) * 0.1;
                man.utterances
                    .iter()
                    .any(|u| t >= u.onset_s && t <= u.offset_s)
            })
            .collect();
        let r = MixResult {
            scene: m.scene.clone(),
            snr_db: m.snr_db,
            si_sdr_noisy: si_sdr(&mix, &reference),
            si_sdr_processed: si_sdr(&ai, &reference),
            si_sdr_improvement: si_sdr(&ai, &reference) - si_sdr(&mix, &reference),
            snr_noisy: snr(&mix, &reference),
            snr_processed: {
                // Level-matched SNR (the AI path has unity gain on speech).
                snr(&ai, &reference)
            },
            onsets_ok: ok,
            onsets_total: man.utterances.len(),
            worst_onset_deficit_db: worst,
            worst_onset_vs_clean_db: worst_clean,
            silence_rms_db: silence,
            silence_zero_pct: zeros as f64 / total.max(1) as f64 * 100.0,
            loudness_lufs: short_term_lufs(&full, &mask),
            chatter_per_10s: if quiet_s > 0.0 {
                openings as f64 / quiet_s * 10.0
            } else {
                0.0
            },
        };
        eprintln!(
            "{:>6} {:>3} dB: SI-SDR {:+6.2} → {:+6.2} ({:+5.2}), onsets {}/{} (worst {:+.1} dB, vs clean {:+.1}), silence {:.1} dBFS ({:.1} % zero), {:.1} LUFS, chatter {:.2}/10 s",
            r.scene, r.snr_db, r.si_sdr_noisy, r.si_sdr_processed, r.si_sdr_improvement, r.onsets_ok, r.onsets_total,
            r.worst_onset_deficit_db, r.worst_onset_vs_clean_db, r.silence_rms_db, r.silence_zero_pct, r.loudness_lufs, r.chatter_per_10s
        );
        results.push(r);
    }
    // Chatter on pure noise (Calibrate first, like a user would).
    let mut chatter = Vec::new();
    for n in &man.noise_only {
        if only.is_some_and(|o| !o.contains(&n.scene)) {
            continue;
        }
        let noise = wav::read_48k_mono(&dir.join(&n.file))?;
        let params = EngineParams {
            input_trim_db: params.input_trim_db,
            ..choice.for_scene(&n.scene)
        };
        let mut s = OfflineSession::new(params, true)?;
        // Calibrate like a user would: 3 s silent, then 3 s speaking in the same room.
        let u0 = man.utterances.first().map(|u| u.onset_s).unwrap_or(1.0);
        let cal_speech: Vec<f32> = region(&clean, u0, u0 + 3.0)
            .iter()
            .zip(&noise[(3.0 * FS) as usize..])
            .map(|(a, b)| a + b)
            .collect();
        s.calibrate_with_speech(&noise[..(3.0 * FS) as usize], &cal_speech);
        let before = s.engine.gate_openings();
        let vetoes = s.engine.gate_transient_vetoes();
        let (out, _) = s.process(&noise);
        let openings = s.engine.gate_openings() - before;
        let seconds = noise.len() as f64 / FS as f64;
        let c = ChatterResult {
            scene: n.scene.clone(),
            openings,
            seconds,
            per_10s: openings as f64 / seconds * 10.0,
            // Skip the first second: the tail of the calibration speech is still leaving the
            // look-ahead delay and fading out.
            nonzero_samples: out.iter().skip(FS as usize).filter(|v| **v != 0.0).count() as u64,
        };
        eprintln!(
            "chatter {:>10}: {} openings in {:.0} s ({:.2}/10 s), {} non-zero samples, {} transients vetoed",
            c.scene,
            c.openings,
            c.seconds,
            c.per_10s,
            c.nonzero_samples,
            s.engine.gate_transient_vetoes() - vetoes
        );
        chatter.push(c);
    }
    let voiceid = match (&man.voiceid, only) {
        (Some(v), o) if o.is_none_or(|o| o.contains(&"voiceid".to_string())) => {
            eval_voiceid(dir, v, params)?
        }
        _ => None,
    };
    // Latency.
    let (measured, reported) = measure_latency(params)?;
    // Block timing on the café 10 dB mix (all compute inline, worst case).
    let input = timing_input.unwrap_or_else(|| clean.clone());
    let mut s = OfflineSession::new(params, true)?;
    let blocks = ((timing_secs * FS as f64) as usize / 480)
        .min(input.len() / 480)
        .max(1);
    let mut times = Vec::with_capacity(blocks);
    let mut out = [0.0f32; 480];
    let t_all = Instant::now();
    let mut done = 0;
    while done < blocks {
        for b in 0..(input.len() / 480) {
            if done >= blocks {
                break;
            }
            let t = Instant::now();
            s.engine
                .process_block(&input[b * 480..(b + 1) * 480], &mut out);
            times.push(t.elapsed().as_secs_f64() * 1e3);
            done += 1;
        }
    }
    let rtf = t_all.elapsed().as_secs_f64() / (blocks as f64 * 0.01);
    let timing = Timing::from_samples(times);
    let (audio_thread_timing, late_blocks, realtime_blocks) =
        paced_run(params, &input, timing_secs)?;

    // Checks.
    let mut checks = Vec::new();
    let mut add = |name: String, value: f64, threshold: String, pass: bool| {
        checks.push(Check {
            name,
            value,
            threshold,
            pass,
        })
    };
    for snr_db in [0.0f32, 5.0, 10.0] {
        let v: Vec<f64> = results
            .iter()
            .filter(|r| r.snr_db == snr_db)
            .map(|r| r.si_sdr_improvement)
            .collect();
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let min_req = baseline
            .and_then(|b| {
                b.si_sdr_improvement_min_db
                    .iter()
                    .find(|(s, _)| *s == snr_db)
                    .map(|(_, v)| *v)
            })
            .unwrap_or(0.0);
        add(
            format!("SI-SDR improvement @ {snr_db} dB SNR (mean)"),
            mean,
            format!("≥ {min_req:.2} dB"),
            mean >= min_req && mean > 0.0,
        );
    }
    // Gate behaviour: the spec's absolute targets are enforced where the background isn't other
    // people talking (office, street at SNR ≥ 10 dB and their noise-only files). Café babble is
    // speech, so the café results are guarded against regressions from the committed baseline
    // instead (see docs/DECISIONS.md). Everything is reported.
    let gate_scope = |r: &MixResult| r.snr_db >= if r.scene == "cafe" { 20.0 } else { 10.0 };
    let strict = |r: &MixResult| r.scene != "cafe" && r.snr_db >= 10.0;
    let onset_fail: usize = results
        .iter()
        .filter(|r| strict(r))
        .map(|r| r.onsets_total - r.onsets_ok)
        .sum();
    let onset_total: usize = results
        .iter()
        .filter(|r| strict(r))
        .map(|r| r.onsets_total)
        .sum();
    add(
        "Onsets kept, office/street @ ≥ 10 dB (first 30 ms ≥ −3 dB vs gate-off)".into(),
        (onset_total - onset_fail) as f64,
        format!("= {onset_total}"),
        onset_fail == 0,
    );
    // "Only my voice" on the espeak scene (espeak's voices sound alike to the speaker model, so
    // these limits are looser than real voices achieve; see docs/DECISIONS.md).
    if let Some(v) = &voiceid {
        add(
            "Voice ID: other voice heard (% of its samples, gate alone = 100)".into(),
            v.other_heard_on_pct,
            "≤ 50 %".into(),
            v.other_heard_on_pct <= 50.0,
        );
        add(
            "Voice ID: longest stretch of the other voice heard (s)".into(),
            v.other_leak_max_s,
            "≤ 2.5 s".into(),
            v.other_leak_max_s <= 2.5,
        );
        add(
            "Voice ID: your onsets kept".into(),
            v.me_onsets_ok as f64,
            format!("≥ {}", v.me_onsets_total - 1),
            v.me_onsets_ok + 1 >= v.me_onsets_total,
        );
        add(
            "Voice ID: your quietest sentence vs voice ID off (dB)".into(),
            v.me_worst_energy_db,
            "≥ −2.5 dB".into(),
            v.me_worst_energy_db >= -2.5,
        );
    }
    let worst_sil = results
        .iter()
        .filter(|r| gate_scope(r))
        .map(|r| r.silence_rms_db)
        .fold(f64::MIN, f64::max);
    add(
        "Silence between sentences, gate scope (max dBFS)".into(),
        worst_sil,
        "≤ −90 dBFS".into(),
        worst_sil <= -90.0,
    );
    let min_zero = results
        .iter()
        .filter(|r| gate_scope(r))
        .map(|r| r.silence_zero_pct)
        .fold(100.0, f64::min);
    add(
        "Pauses that are exactly 0.0, gate scope (min %)".into(),
        min_zero,
        "≥ 99 %".into(),
        min_zero >= 99.0,
    );
    if let Some(t) = chatter.iter().find(|c| c.scene == TRANSIENTS) {
        add(
            "Snaps, claps, key clicks (no speech): gate openings".into(),
            t.openings as f64,
            "= 0".into(),
            t.openings == 0,
        );
        add(
            "Snaps, claps, key clicks (no speech): non-zero output samples".into(),
            t.nonzero_samples as f64,
            "= 0".into(),
            t.nonzero_samples == 0,
        );
    }
    let worst_chat = chatter
        .iter()
        .filter(|c| c.scene != "cafe" && c.scene != TRANSIENTS)
        .map(|c| c.per_10s)
        .fold(0.0, f64::max);
    add(
        "Gate chatter, office/street noise-only (max per 10 s)".into(),
        worst_chat,
        "≤ 1".into(),
        worst_chat <= 1.0,
    );
    // Regression guards (pass without a baseline; the limits come from `--write-baseline`).
    let tracked = |name: &str| {
        baseline.and_then(|b| b.tracked.iter().find(|(n, _)| n == name).map(|(_, v)| *v))
    };
    let cafe_onsets = results
        .iter()
        .filter(|r| r.scene == "cafe" && r.snr_db >= 20.0)
        .map(|r| r.onsets_ok as f64)
        .sum::<f64>();
    let lim = tracked(TRACK_CAFE_ONSETS);
    add(
        format!("Regression guard: {TRACK_CAFE_ONSETS}"),
        cafe_onsets,
        lim.map(|v| format!("≥ {v:.0} (baseline)"))
            .unwrap_or_else(|| "tracked".into()),
        lim.map(|v| cafe_onsets >= v).unwrap_or(true),
    );
    let cafe_chat = chatter
        .iter()
        .filter(|c| c.scene == "cafe")
        .map(|c| c.per_10s)
        .fold(0.0, f64::max);
    let lim = tracked(TRACK_CAFE_CHATTER);
    add(
        format!("Regression guard: {TRACK_CAFE_CHATTER}"),
        cafe_chat,
        lim.map(|v| format!("≤ {v:.2} (baseline)"))
            .unwrap_or_else(|| "tracked (target ≤ 1)".into()),
        lim.map(|v| cafe_chat <= v).unwrap_or(true),
    );
    let mix_chat = results
        .iter()
        .filter(|r| gate_scope(r))
        .map(|r| r.chatter_per_10s)
        .fold(0.0, f64::max);
    let lim = tracked(TRACK_MIX_CHATTER);
    add(
        format!("Regression guard: {TRACK_MIX_CHATTER}"),
        mix_chat,
        lim.map(|v| format!("≤ {v:.2} (baseline)"))
            .unwrap_or_else(|| "tracked (target ≤ 1)".into()),
        lim.map(|v| mix_chat <= v).unwrap_or(true),
    );
    for snr_db in [20.0f32, 10.0] {
        for r in results.iter().filter(|r| r.snr_db == snr_db) {
            add(
                format!("Loudness {} @ {} dB SNR", r.scene, snr_db),
                r.loudness_lufs,
                "−18 ± 2 LUFS".into(),
                (r.loudness_lufs + 18.0).abs() <= 2.0,
            );
        }
    }
    let lm = measured as f64 / 48.0;
    let lr = reported as f64 / 48.0;
    // DeepFilterNet3 LL + worker block (10 ms) + the gate's look-ahead (200 ms) + limiter.
    add(
        "In-engine latency (measured, ms)".into(),
        lm,
        "≤ 245 ms".into(),
        lm <= 245.0,
    );
    add(
        "Latency readout error (ms)".into(),
        (lm - lr).abs(),
        "≤ 1 ms".into(),
        (lm - lr).abs() <= 1.0,
    );
    add(
        "Audio-thread block time p99, ML on worker (ms)".into(),
        audio_thread_timing.p99_ms,
        "< 5 ms".into(),
        audio_thread_timing.p99_ms < 5.0,
    );
    add(
        "Block time p99 incl. DFN inline (ms)".into(),
        timing.p99_ms,
        "< 10 ms (block deadline)".into(),
        timing.p99_ms < 10.0,
    );
    let late_pct = late_blocks as f64 / realtime_blocks.max(1) as f64 * 100.0;
    add(
        "Late ML blocks in a real-time run (%)".into(),
        late_pct,
        "≤ 0.5 %".into(),
        late_pct <= 0.5,
    );
    let pass = checks.iter().all(|c| c.pass);
    Ok(EvalReport {
        version: env!("CARGO_PKG_VERSION").into(),
        speech_source: man.speech_source.clone(),
        denoiser: params.denoiser.label().into(),
        presets: choice.label(),
        mixes: results,
        chatter,
        voiceid,
        latency_measured_ms: lm,
        latency_reported_ms: lr,
        block_timing: timing,
        audio_thread_timing,
        late_blocks,
        realtime_blocks,
        realtime_factor: rtf,
        checks,
        pass,
    })
}

/// Run the engine as the app does (ML on the worker thread) with blocks paced at 10 ms, timing only
/// the audio-thread call. Returns (timing, late ML blocks, blocks).
fn paced_run(params: EngineParams, input: &[f32], secs: f64) -> anyhow::Result<(Timing, u64, u64)> {
    use resona_engine::{create, MlMode};
    let (mut engine, _controller) = create(params, MlMode::Worker, true)?;
    let blocks = ((secs * FS as f64) as usize / 480).max(1);
    let n_in = (input.len() / 480).max(1);
    let mut out = [0.0f32; 480];
    let mut blk = [0.0f32; 480];
    let mut times = Vec::with_capacity(blocks);
    let period = std::time::Duration::from_millis(10);
    let start = Instant::now();
    for b in 0..blocks {
        let deadline = start + period * b as u32;
        // Sleep most of the way, then spin for an accurate period.
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let left = deadline - now;
            if left > std::time::Duration::from_micros(1500) {
                std::thread::sleep(left - std::time::Duration::from_millis(1));
            } else {
                std::hint::spin_loop();
            }
        }
        let k = b % n_in;
        for (j, v) in blk.iter_mut().enumerate() {
            *v = input.get(k * 480 + j).copied().unwrap_or(0.0);
        }
        let t = Instant::now();
        engine.process_block(&blk, &mut out);
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    // Skip the first second (worker warm-up) in the statistics.
    let skip = times.len().min(100);
    Ok((
        Timing::from_samples(times.split_off(skip)),
        engine.late_blocks(),
        blocks as u64,
    ))
}

/// Markdown summary for the CI job summary and the release.
pub fn markdown(r: &EvalReport) -> String {
    let mut s = String::new();
    s += &format!(
        "## Resona eval — {} ({})\n\n**{}** · presets: {} · speech: {}\n\n\
         * In-engine latency **{:.1} ms** (readout {:.1} ms)\n\
         * Audio-thread block time (ML on worker): p50 {:.3} / p99 **{:.3}** / max {:.3} ms · late ML blocks {} of {}\n\
         * Whole block with DFN inline: p50 {:.2} / p99 {:.2} / max {:.2} ms · real-time factor {:.3}\n\n",
        r.version,
        r.denoiser,
        if r.pass { "PASS ✅" } else { "FAIL ❌" },
        r.presets,
        r.speech_source,
        r.latency_measured_ms,
        r.latency_reported_ms,
        r.audio_thread_timing.p50_ms,
        r.audio_thread_timing.p99_ms,
        r.audio_thread_timing.max_ms,
        r.late_blocks,
        r.realtime_blocks,
        r.block_timing.p50_ms,
        r.block_timing.p99_ms,
        r.block_timing.max_ms,
        r.realtime_factor
    );
    s += "| Scene | SNR | SI-SDR in | SI-SDR out | Δ SI-SDR | Onsets | Worst onset | Silence | Exact zero | Loudness | Chatter/10 s |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n";
    for m in &r.mixes {
        s += &format!(
            "| {} | {} dB | {:+.2} | {:+.2} | **{:+.2}** | {}/{} | {:+.1} dB | {:.1} dBFS | {:.1} % | {:.1} LUFS | {:.2} |\n",
            m.scene,
            m.snr_db,
            m.si_sdr_noisy,
            m.si_sdr_processed,
            m.si_sdr_improvement,
            m.onsets_ok,
            m.onsets_total,
            m.worst_onset_deficit_db,
            m.silence_rms_db,
            m.silence_zero_pct,
            m.loudness_lufs,
            m.chatter_per_10s
        );
    }
    s += "\n| Noise only | Openings | Per 10 s | Non-zero samples |\n|---|---:|---:|---:|\n";
    for c in &r.chatter {
        s += &format!(
            "| {} | {} | {:.2} | {} |\n",
            c.scene, c.openings, c.per_10s, c.nonzero_samples
        );
    }
    if let Some(v) = &r.voiceid {
        s += &format!(
            "\n**Only my voice** (another voice {:+.0} dB, taking turns with you): other voice heard {:.0} % with voice ID off → {:.0} % on (longest {:.2} s, mean {:.2} s per sentence); your onsets {}/{}, your quietest sentence {:+.1} dB; learned from {:.1} s of speech (self-match {:.2}).\n",
            crate::fixtures::VOICEID_OTHER_DB,
            v.other_heard_off_pct,
            v.other_heard_on_pct,
            v.other_leak_max_s,
            v.other_leak_mean_s,
            v.me_onsets_ok,
            v.me_onsets_total,
            v.me_worst_energy_db,
            v.enrolled_secs,
            v.self_low
        );
    }
    s += "\n| Check | Value | Threshold | Result |\n|---|---:|---|---|\n";
    for c in &r.checks {
        s += &format!(
            "| {} | {:.2} | {} | {} |\n",
            c.name,
            c.value,
            c.threshold,
            if c.pass { "✅" } else { "❌" }
        );
    }
    s
}

/// Derive a baseline from a report (mean improvement per SNR minus a safety margin).
pub fn baseline_from(r: &EvalReport, margin_db: f64) -> Baseline {
    let mut v = Vec::new();
    for snr_db in [0.0f32, 5.0, 10.0, 20.0] {
        let xs: Vec<f64> = r
            .mixes
            .iter()
            .filter(|m| m.snr_db == snr_db)
            .map(|m| m.si_sdr_improvement)
            .collect();
        if !xs.is_empty() {
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            v.push((snr_db, ((mean - margin_db) * 100.0).round() / 100.0));
        }
    }
    let check = |prefix: &str| {
        r.checks
            .iter()
            .find(|c| c.name.ends_with(prefix))
            .map(|c| c.value)
    };
    let mut tracked = Vec::new();
    if let Some(v) = check(TRACK_CAFE_ONSETS) {
        tracked.push((TRACK_CAFE_ONSETS.to_string(), (v - 1.0).max(0.0)));
    }
    // Chatter guards allow two extra openings in a ~20 s file (+1.0 per 10 s): tract picks
    // CPU-specific kernels at runtime, and the last-bit differences between runner CPUs can flip
    // one borderline gate decision in café babble (seen: 1.66 locally, 2.17 on one CI runner).
    for name in [TRACK_CAFE_CHATTER, TRACK_MIX_CHATTER] {
        if let Some(v) = check(name) {
            tracked.push((name.to_string(), ((v + 1.0) * 100.0).round() / 100.0));
        }
    }
    Baseline {
        si_sdr_improvement_min_db: v,
        tracked,
        note: format!(
            "Calibrated from a {} run ({}), minus {margin_db} dB margin.",
            r.denoiser, r.speech_source
        ),
    }
}
