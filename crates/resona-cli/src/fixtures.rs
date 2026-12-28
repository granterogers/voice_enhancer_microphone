//! Test-audio generator: clean speech track with known onsets, synthetic noise scenes, mixes.

use crate::wav;
use resona_dsp::biquad::{Biquad, Coefs};
use resona_engine::testsig::{voice_like, Noise};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FS: f32 = 48_000.0;
pub const SNRS: [f32; 4] = [20.0, 10.0, 5.0, 0.0];
pub const SCENES: [&str; 3] = ["cafe", "office", "street"];
/// The noise-only scene of snaps, claps and key clicks.
pub const TRANSIENTS: &str = "transients";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Utterance {
    pub onset_s: f64,
    pub offset_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mix {
    pub file: String,
    pub scene: String,
    pub snr_db: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub clean: String,
    pub speech_source: String,
    pub duration_s: f64,
    pub utterances: Vec<Utterance>,
    pub mixes: Vec<Mix>,
    /// Noise-only versions of each scene (same noise as in the mixes), for chatter tests.
    pub noise_only: Vec<Mix>,
    /// "Only my voice": the user and a second voice (a video, the TV) taking turns.
    #[serde(default)]
    pub voiceid: Option<VoiceIdFixture>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VoiceIdFixture {
    /// The user reading two sentences in the room (what calibration would learn from).
    pub enrol: String,
    pub file: String,
    /// Where the user talks, and where the other voice does.
    pub me: Vec<Utterance>,
    pub other: Vec<Utterance>,
    /// The other voice's level relative to the user's (dB).
    pub other_rel_db: f32,
}

/// The other voice's level relative to the user's.
pub const VOICEID_OTHER_DB: f32 = -6.0;

/// Enrolment audio, the scene, the user's utterances, the other voice's.
type VoiceIdScene = (Vec<f32>, Vec<f32>, Vec<Utterance>, Vec<Utterance>);

/// The voice-ID scene from `voiceid_me_*` (the user) and `voiceid_tv_*` (another voice) clips:
/// enrolment = the user's first two clips; the scene alternates the user's other clips with the
/// other voice, with pauses from 0.6 s (one answering the other) to 5 s (a fresh start, nothing
/// to go on but the voice itself). Low office noise underneath.
fn voiceid_scene(me: &[Vec<f32>], tv: &[Vec<f32>]) -> Option<VoiceIdScene> {
    if me.len() < 6 || tv.is_empty() {
        return None;
    }
    let norm = |c: &[f32], db: f32| -> Vec<f32> {
        let g = 10f32.powf(db / 20.0) / rms(c).max(1e-9);
        c.iter().map(|v| v * g).collect()
    };
    let mut enrol = vec![0.0f32; (0.5 * FS) as usize];
    for c in &me[..2] {
        enrol.extend(norm(c, -24.0));
        enrol.extend(std::iter::repeat_n(0.0, (0.6 * FS) as usize));
    }
    // (who, pause after): the other voice opens after silence, answers and is answered.
    let plan: [(bool, f32); 14] = [
        (false, 1.0),
        (true, 1.2),
        (false, 4.5),
        (true, 0.6),
        (false, 0.8),
        (true, 5.0),
        (false, 1.5),
        (true, 2.0),
        (false, 0.6),
        (true, 4.0),
        (false, 5.0),
        (true, 1.0),
        (false, 1.0),
        (true, 2.0),
    ];
    let mut x = vec![0.0f32; (1.5 * FS) as usize];
    let (mut mu, mut ou) = (Vec::new(), Vec::new());
    let (mut mi, mut ti) = (2usize, 0usize);
    for (is_me, pause) in plan {
        let clip = if is_me {
            let c = norm(&me[mi % me.len()], -24.0);
            mi += 1;
            if mi >= me.len() {
                mi = 2;
            }
            c
        } else {
            let c = norm(&tv[ti % tv.len()], -24.0 + VOICEID_OTHER_DB);
            ti += 1;
            c
        };
        let on = x.len();
        x.extend_from_slice(&clip);
        let u = Utterance {
            onset_s: on as f64 / FS as f64,
            offset_s: x.len() as f64 / FS as f64,
        };
        if is_me {
            mu.push(u)
        } else {
            ou.push(u)
        }
        x.extend(std::iter::repeat_n(0.0, (pause * FS) as usize));
    }
    // Office noise 30 dB below the user.
    for (buf, seed) in [(&mut enrol, 900u64), (&mut x, 901)] {
        let n = scene("office", buf.len(), &[], seed);
        let g = 10f32.powf(-54.0 / 20.0) / rms(&n).max(1e-9);
        buf.iter_mut().zip(&n).for_each(|(v, w)| *v += w * g);
    }
    Some((enrol, x, mu, ou))
}

fn active_bounds(x: &[f32]) -> Option<(usize, usize)> {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak <= 0.0 {
        return None;
    }
    // 5 ms frames above -40 dB relative to the clip peak.
    let thr = peak * 0.01;
    let f = 240;
    let frames: Vec<bool> = x
        .chunks(f)
        .map(|c| c.iter().any(|v| v.abs() > thr))
        .collect();
    let first = frames.iter().position(|&a| a)?;
    let last = frames.iter().rposition(|&a| a)?;
    Some((first * f, ((last + 1) * f).min(x.len())))
}

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt() as f32
}

/// Load TTS clips (`speech_*.wav`, `babble_*.wav`) or fall back to the formant synthesiser.
fn load_clips(tts: Option<&Path>, prefix: &str) -> Vec<Vec<f32>> {
    let Some(dir) = tts else { return Vec::new() };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.retain(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".wav"))
    });
    files.sort();
    files
        .iter()
        .filter_map(|p| wav::read_48k_mono(p).ok())
        .filter_map(|x| active_bounds(&x).map(|(a, b)| x[a..b].to_vec()))
        .collect()
}

/// Build the clean track: utterances separated by pauses of 1.5–5 s (some long enough to reach
/// full mute), normalised to -24 dBFS active RMS.
fn clean_track(clips: &[Vec<f32>]) -> (Vec<f32>, Vec<Utterance>) {
    let pauses = [2.0, 1.5, 5.0, 2.5, 1.8, 4.5, 2.2, 3.0, 1.6, 5.0, 2.0, 3.5];
    let mut x = vec![0.0f32; (1.5 * FS) as usize];
    let mut utt = Vec::new();
    let synth: Vec<Vec<f32>>;
    let clips = if clips.is_empty() {
        // Formant synthesiser fallback: 1.2 s phrases.
        synth = (0..10)
            .map(|k| {
                (0..(1.2 * FS) as usize)
                    .map(|i| voice_like(k as f64 * 2.0 + i as f64 / FS as f64) as f32)
                    .collect()
            })
            .collect();
        &synth
    } else {
        clips
    };
    for (i, c) in clips.iter().enumerate() {
        let on = x.len();
        x.extend_from_slice(c);
        utt.push(Utterance {
            onset_s: on as f64 / FS as f64,
            offset_s: x.len() as f64 / FS as f64,
        });
        x.extend(std::iter::repeat_n(
            0.0,
            (pauses[i % pauses.len()] * FS) as usize,
        ));
    }
    // Normalise speech-active RMS to -24 dBFS.
    let active: Vec<f32> = utt
        .iter()
        .flat_map(|u| {
            x[(u.onset_s * FS as f64) as usize..(u.offset_s * FS as f64) as usize]
                .iter()
                .copied()
        })
        .collect();
    let g = 10f32.powf(-24.0 / 20.0) / rms(&active).max(1e-9);
    x.iter_mut().for_each(|v| *v *= g);
    (x, utt)
}

struct Gen {
    n: Noise,
    pink: [f32; 7],
    brown: f32,
}

impl Gen {
    fn new(seed: u64) -> Self {
        Self {
            n: Noise::new(seed),
            pink: [0.0; 7],
            brown: 0.0,
        }
    }
    fn white(&mut self) -> f32 {
        self.n.white()
    }
    /// Paul Kellet's pink-noise filter.
    fn pink(&mut self) -> f32 {
        let w = self.white();
        let b = &mut self.pink;
        b[0] = 0.99886 * b[0] + w * 0.055_517_9;
        b[1] = 0.99332 * b[1] + w * 0.075_075_9;
        b[2] = 0.96900 * b[2] + w * 0.153_852;
        b[3] = 0.86650 * b[3] + w * 0.310_485_6;
        b[4] = 0.55000 * b[4] + w * 0.532_952_2;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let p = b.iter().sum::<f32>() + w * 0.5362;
        b[6] = w * 0.115926;
        p * 0.11
    }
    fn brown(&mut self) -> f32 {
        self.brown = (self.brown + 0.02 * self.white()) * 0.998;
        self.brown * 3.5
    }
    fn uniform(&mut self) -> f32 {
        self.white() * 0.5 + 0.5
    }
}

fn add(dst: &mut [f32], src: &[f32], at: usize, gain: f32) {
    for (i, v) in src.iter().enumerate() {
        if let Some(d) = dst.get_mut(at + i) {
            *d += v * gain;
        }
    }
}

/// Noise-only scene of sounds that must never open the gate: finger snaps, claps and key clicks
/// in a quiet room, one every 0.6–1.6 s, each peaking from 10 dB below to 20 dB above the speech
/// level (`speech_rms`).
pub fn transients(n: usize, speech_rms: f32, seed: u64) -> Vec<f32> {
    let mut g = Gen::new(seed);
    let mut x: Vec<f32> = (0..n).map(|_| g.pink() * speech_rms * 0.01).collect();
    let mut t = (1.0 * FS) as usize;
    let mut kind = 0;
    let mut bp_hi = Biquad::new(Coefs::highpass(1500.0, 0.707, FS));
    let mut bp_lo = Biquad::new(Coefs::lowpass(4500.0, 0.707, FS));
    let mut hp = Biquad::new(Coefs::highpass(1500.0, 0.707, FS));
    while t < n {
        let len = (0.08 * FS) as usize;
        let ev: Vec<f32> = match kind % 3 {
            // Finger snap: a band-limited crack with a short ring around 2–3 kHz.
            0 => {
                let f = 2000.0 + 1000.0 * g.uniform();
                (0..len)
                    .map(|i| {
                        let e = (-(i as f32) / (0.004 * FS)).exp();
                        (bp_lo.tick(bp_hi.tick(g.white())) * 1.5
                            + (2.0 * std::f32::consts::PI * f * i as f32 / FS).sin() * 0.5)
                            * e
                    })
                    .collect()
            }
            // Clap: two broadband bursts 8 ms apart, longer decay.
            1 => (0..len)
                .map(|i| {
                    let a = (-(i as f32) / (0.009 * FS)).exp();
                    let j = i as f32 - 0.008 * FS;
                    let b = if j >= 0.0 {
                        (-j / (0.009 * FS)).exp()
                    } else {
                        0.0
                    };
                    g.white() * (a + 0.7 * b)
                })
                .collect(),
            // Key click: a short high-passed tick.
            _ => (0..len)
                .map(|i| hp.tick(g.white()) * (-(i as f32) / (0.0015 * FS)).exp())
                .collect(),
        };
        kind += 1;
        // Peak 10 ms RMS of the event at speech −10 … +20 dB.
        let peak = ev
            .chunks((0.01 * FS) as usize)
            .map(rms)
            .fold(0.0f32, f32::max)
            .max(1e-9);
        let level_db = -10.0 + 30.0 * g.uniform();
        add(
            &mut x,
            &ev,
            t,
            speech_rms * 10f32.powf(level_db / 20.0) / peak,
        );
        t += ((0.6 + 1.0 * g.uniform()) * FS) as usize;
    }
    x
}

/// Synthesise one noise scene of length `n`.
pub fn scene(name: &str, n: usize, babble: &[Vec<f32>], seed: u64) -> Vec<f32> {
    let mut g = Gen::new(seed);
    let mut x = vec![0.0f32; n];
    let secs = n as f32 / FS;
    let babble_track = |g: &mut Gen, level: f32| -> Vec<f32> {
        let mut b = vec![0.0f32; n];
        if babble.is_empty() {
            for (i, v) in b.iter_mut().enumerate() {
                *v = voice_like(i as f64 / FS as f64 * 1.13 + 0.37) as f32 * 0.5
                    + voice_like(i as f64 / FS as f64 * 0.91 + 1.1) as f32 * 0.5;
            }
        } else {
            // Four overlapping talkers, staggered.
            for talker in 0..4 {
                let mut t = (g.uniform() * 2.0 * FS) as usize;
                let mut k = talker;
                while t < n {
                    let c = &babble[k % babble.len()];
                    add(&mut b, c, t, 0.5);
                    t += c.len() + (g.uniform() * 0.6 * FS) as usize;
                    k += 3;
                }
            }
        }
        // Distant room: low-passed.
        let mut lp = Biquad::new(Coefs::lowpass(3500.0, 0.707, FS));
        lp.process(&mut b);
        let r = rms(&b).max(1e-9);
        b.iter_mut().for_each(|v| *v *= level / r);
        b
    };
    match name {
        "cafe" => {
            let b = babble_track(&mut g, 0.05);
            for (i, v) in x.iter_mut().enumerate() {
                *v = b[i] + g.pink() * 0.01;
            }
            // Laughter-level peaks: a nearby table bursts out (+12 dB for 0.5 s) every 18–30 s.
            let mut t = (4.0 * FS) as usize;
            while t + (FS as usize) < n {
                let seg: Vec<f32> = b[t..t + (0.5 * FS) as usize].to_vec();
                add(&mut x, &seg, t, 3.0);
                t += ((18.0 + 12.0 * g.uniform()) * FS) as usize;
            }
            // Cup/spoon clinks.
            let mut t = (2.0 * FS) as usize;
            while t < n {
                let f = 2500.0 + 1500.0 * g.uniform();
                let clink: Vec<f32> = (0..(0.08 * FS) as usize)
                    .map(|i| {
                        (2.0 * std::f32::consts::PI * f * i as f32 / FS).sin()
                            * (-(i as f32) / (0.012 * FS)).exp()
                            * 0.15
                    })
                    .collect();
                add(&mut x, &clink, t, 1.0);
                t += ((1.5 + 4.0 * g.uniform()) * FS) as usize;
            }
        }
        "office" => {
            // HVAC hum (50 Hz + harmonics) with airflow noise.
            let mut air = Biquad::new(Coefs::lowpass(800.0, 0.707, FS));
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 / FS;
                let mut hum = 0.0;
                for h in 1..6 {
                    hum +=
                        (2.0 * std::f32::consts::PI * 50.0 * h as f32 * t).sin() * 0.01 / h as f32;
                }
                *v = hum + air.tick(g.white()) * 0.03;
            }
            // Keyboard typing bursts: filtered transients every 80–250 ms.
            let mut t = (1.0 * FS) as usize;
            let mut hp = Biquad::new(Coefs::highpass(1500.0, 0.707, FS));
            while t < n {
                let burst_end = t + ((2.0 + 3.0 * g.uniform()) * FS) as usize;
                while t < burst_end.min(n) {
                    let len = (0.006 * FS) as usize;
                    let click: Vec<f32> = (0..len)
                        .map(|i| hp.tick(g.white()) * (-(i as f32) / (0.0015 * FS)).exp() * 0.25)
                        .collect();
                    add(&mut x, &click, t, 1.0);
                    t += ((0.08 + 0.17 * g.uniform()) * FS) as usize;
                }
                t += ((1.0 + 3.0 * g.uniform()) * FS) as usize;
            }
        }
        "street" => {
            for v in x.iter_mut() {
                *v = g.brown() * 0.06 + g.white() * 0.003;
            }
            // Door slams: low thump + rattle every ~7 s.
            let mut t = (3.0 * FS) as usize;
            let mut lp = Biquad::new(Coefs::lowpass(300.0, 0.9, FS));
            while t < n {
                let len = (0.4 * FS) as usize;
                let slam: Vec<f32> = (0..len)
                    .map(|i| {
                        let e = (-(i as f32) / (0.06 * FS)).exp();
                        (lp.tick(g.white()) * 2.0
                            + (2.0 * std::f32::consts::PI * 60.0 * i as f32 / FS).sin())
                            * e
                            * 0.4
                    })
                    .collect();
                add(&mut x, &slam, t, 1.0);
                t += ((6.0 + 2.0 * g.uniform()) * FS) as usize;
            }
        }
        _ => {}
    }
    let _ = secs;
    x
}

/// Generate the whole fixture set into `out`.
pub fn generate(out: &Path, tts: Option<&Path>) -> anyhow::Result<Manifest> {
    std::fs::create_dir_all(out)?;
    let speech = load_clips(tts, "speech_");
    let babble = load_clips(tts, "babble_");
    let source = if speech.is_empty() {
        "formant-synth".to_string()
    } else {
        format!("tts ({} clips)", speech.len())
    };
    let (clean, utterances) = clean_track(&speech);
    wav::write_48k_mono_f32(&out.join("clean.wav"), &clean)?;
    let active: Vec<f32> = utterances
        .iter()
        .flat_map(|u| {
            clean[(u.onset_s * FS as f64) as usize..(u.offset_s * FS as f64) as usize]
                .iter()
                .copied()
        })
        .collect();
    let speech_rms = rms(&active);
    let mut mixes = Vec::new();
    let mut noise_only = Vec::new();
    for (si, sc) in SCENES.iter().enumerate() {
        let noise = scene(sc, clean.len(), &babble, 100 + si as u64);
        let nr = rms(&noise).max(1e-9);
        // Noise-only file at the 15 dB SNR noise level (the spec's "babble at −15 dB" scene).
        let g10 = speech_rms / nr / 10f32.powf(15.0 / 20.0);
        let no: Vec<f32> = noise.iter().map(|v| v * g10).collect();
        let f = format!("noise_{sc}.wav");
        wav::write_48k_mono_f32(&out.join(&f), &no)?;
        noise_only.push(Mix {
            file: f,
            scene: sc.to_string(),
            snr_db: 15.0,
        });
        for snr in SNRS {
            let g = speech_rms / nr / 10f32.powf(snr / 20.0);
            let m: Vec<f32> = clean.iter().zip(&noise).map(|(s, n)| s + n * g).collect();
            let f = format!("mix_{sc}_{}db.wav", snr as i32);
            wav::write_48k_mono_f32(&out.join(&f), &m)?;
            mixes.push(Mix {
                file: f,
                scene: sc.to_string(),
                snr_db: snr,
            });
        }
    }
    // Snaps, claps and key clicks: noise-only (they must never open the gate).
    let tr = transients(clean.len(), speech_rms, 200);
    let f = "noise_transients.wav".to_string();
    wav::write_48k_mono_f32(&out.join(&f), &tr)?;
    noise_only.push(Mix {
        file: f,
        scene: TRANSIENTS.to_string(),
        snr_db: 0.0,
    });
    let voiceid = match voiceid_scene(
        &load_clips(tts, "voiceid_me_"),
        &load_clips(tts, "voiceid_tv_"),
    ) {
        Some((enrol, x, me, other)) => {
            wav::write_48k_mono_f32(&out.join("voiceid_enrol.wav"), &enrol)?;
            wav::write_48k_mono_f32(&out.join("voiceid_scene.wav"), &x)?;
            Some(VoiceIdFixture {
                enrol: "voiceid_enrol.wav".into(),
                file: "voiceid_scene.wav".into(),
                me,
                other,
                other_rel_db: VOICEID_OTHER_DB,
            })
        }
        None => None,
    };
    let man = Manifest {
        clean: "clean.wav".into(),
        speech_source: source,
        duration_s: clean.len() as f64 / FS as f64,
        utterances,
        mixes,
        noise_only,
        voiceid,
    };
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&man)?,
    )?;
    Ok(man)
}
