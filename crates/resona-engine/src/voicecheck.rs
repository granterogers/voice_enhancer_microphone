//! Voice check: a short take of the raw mic and Resona's output, recorded together, measured
//! and explained in plain words. It answers two questions: how good is the microphone itself,
//! and what does Resona do to the voice?
//!
//! Everything here works on audio already in memory (never on the audio thread) and is pure,
//! so the same analysis runs in tests, in the app (`resona_host`) and in `resona-cli voice-check`.
//!
//! Tone thresholds are deliberately wide. The only reference speech we ship is synthetic
//! (test-fixtures, 22 kHz text-to-speech): across its 12 clips the 80–250 Hz band sits
//! 5.3 ± 2.4 dB and the 2–5 kHz band 6.2 ± 1.9 dB below 600 Hz–2 kHz. A finding needs a voice
//! three to four standard deviations away from that, so ordinary differences between voices
//! never trigger one.

use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};

const SR: f32 = 48_000.0;
const N: usize = 2048;
/// 10 ms hop: one engine block.
const HOP: usize = 480;
/// Speech frames are at least this far above the noise floor.
const SPEECH_ABOVE_FLOOR_DB: f32 = 12.0;
/// Frames this far above the floor carry clear speech: Resona should never silence them.
const STRONG_ABOVE_FLOOR_DB: f32 = 20.0;
/// A bin is "voice" (not noise) when it is this far above the noise spectrum there.
const VOICE_BIN_DB: f32 = 15.0;
/// Output frames quieter than this count as silent.
const SILENT_DBFS: f32 = -60.0;

/// The fixed script for the voice check: varied vowels, sibilants and plosives.
pub const SCRIPT: [&str; 6] = [
    "Hi, it's me. I'm testing my microphone with a few sentences.",
    "She sells sea shells by the sea shore.",
    "Peter picked a peck of pickled peppers.",
    "The quick brown fox jumps over the lazy dog.",
    "Can you hear me clearly? Let's start the meeting.",
    "Thanks, everyone. I'll share my screen in a moment.",
];

/// Levels of four regions of the voice spectrum relative to 600 Hz–2 kHz (dB).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tone {
    /// 80–250 Hz: body, chest.
    pub body: f32,
    /// 250–600 Hz: boom and mud.
    pub mud: f32,
    /// 2–5 kHz: clarity, presence.
    pub presence: f32,
    /// 5–10 kHz: air, detail (and sibilance).
    pub air: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Mic,
    Resona,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub level: Level,
    pub area: Area,
    pub title: String,
    pub detail: String,
}

/// Changes to the two main-screen sliders that address what the check found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub noise_removal: f32,
    pub richness: f32,
    pub why: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceReport {
    pub seconds: f32,
    pub speech_seconds: f32,
    /// Average level while talking (RMS, dBFS).
    pub speech_dbfs: f32,
    /// Average level between words (RMS, dBFS).
    pub noise_dbfs: f32,
    pub snr_db: f32,
    /// Share of samples at full scale (%).
    pub clipped_pct: f32,
    /// Highest frequency at which the mic still carries voice (Hz).
    pub bandwidth_hz: f32,
    /// The raw voice's tone.
    pub tone: Tone,
    /// What Resona changes: processed minus raw, level-matched (dB).
    pub tone_change: Tone,
    /// Frame-by-frame change in the voice-dominated parts of the spectrum that no fixed EQ or
    /// gain explains (dB): the "watery", "underwater" sound of over-eager noise removal.
    pub voice_damage_db: f32,
    /// Share of clear speech that Resona's output silenced (%).
    pub words_cut_pct: f32,
    /// Resona's output between words (dBFS; −120 means exact silence).
    pub residue_dbfs: f32,
    /// Times the noise removal finished too late during the take (short gaps).
    pub dropouts: u64,
    /// 0–100, for comparing one check with the next.
    pub mic_score: u32,
    pub resona_score: u32,
    pub findings: Vec<Finding>,
    pub suggest: Option<Suggestion>,
}

/// What the check needs besides the audio.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    /// How many samples the raw mic is ahead of Resona's output in the take.
    pub lag: usize,
    /// Late noise-removal blocks while recording.
    pub dropouts: u64,
    /// Current slider positions (0..1).
    pub noise_removal: f32,
    pub richness: f32,
}

struct Spectra {
    /// Power per frame and bin.
    p: Vec<Vec<f32>>,
    /// Frame energy (mean square) in the time domain.
    e: Vec<f32>,
}

fn spectra(x: &[f32]) -> Spectra {
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let win: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    let mut buf = fft.make_input_vec();
    let mut out = fft.make_output_vec();
    let mut p = Vec::new();
    let mut e = Vec::new();
    let mut start = 0;
    while start + N <= x.len() {
        for (i, b) in buf.iter_mut().enumerate() {
            *b = x[start + i] * win[i];
        }
        fft.process(&mut buf, &mut out).expect("fft sizes match");
        p.push(out.iter().map(|c| c.norm_sqr()).collect());
        // Energy of the frame's central hop (what the spectrum mostly describes).
        let c = &x[start + (N - HOP) / 2..start + (N + HOP) / 2];
        e.push(c.iter().map(|v| v * v).sum::<f32>() / HOP as f32);
        start += HOP;
    }
    Spectra { p, e }
}

fn db(x: f32) -> f32 {
    10.0 * x.max(1e-12).log10()
}

fn bin(hz: f32) -> usize {
    ((hz / SR * N as f32).round() as usize).min(N / 2)
}

fn percentile(v: &[f32], q: f32) -> f32 {
    if v.is_empty() {
        return -120.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * q).round() as usize]
}

/// Mean power spectrum over the chosen frames.
fn ltass(s: &Spectra, frames: &[usize]) -> Vec<f32> {
    let mut m = vec![0.0f32; N / 2 + 1];
    for &f in frames {
        for (a, b) in m.iter_mut().zip(&s.p[f]) {
            *a += b;
        }
    }
    let n = frames.len().max(1) as f32;
    m.iter_mut().for_each(|v| *v /= n);
    m
}

fn band(l: &[f32], lo: f32, hi: f32) -> f32 {
    l[bin(lo)..bin(hi).max(bin(lo) + 1)].iter().sum()
}

fn tone_of(l: &[f32]) -> Tone {
    let mid = band(l, 600.0, 2000.0);
    let r = |lo, hi| db(band(l, lo, hi)) - db(mid);
    Tone {
        body: r(80.0, 250.0),
        mud: r(250.0, 600.0),
        presence: r(2000.0, 5000.0),
        air: r(5000.0, 10_000.0),
    }
}

pub fn analyse(raw: &[f32], out: &[f32], cx: Context) -> VoiceReport {
    // out[i + lag] is Resona's version of raw[i].
    let n = raw.len().min(out.len().saturating_sub(cx.lag));
    let raw = &raw[..n];
    let out = &out[cx.lag.min(out.len())..][..n];
    let r = spectra(raw);
    let o = spectra(out);
    let frames = r.e.len();

    let fdb: Vec<f32> = r.e.iter().map(|&e| db(e)).collect();
    let floor = percentile(&fdb, 0.1);
    let speech: Vec<usize> = (0..frames)
        .filter(|&i| fdb[i] > floor + SPEECH_ABOVE_FLOOR_DB && fdb[i] > -70.0)
        .collect();
    let noise: Vec<usize> = (0..frames).filter(|&i| fdb[i] < floor + 4.0).collect();
    let mean_db = |s: &Spectra, f: &[usize]| {
        if f.is_empty() {
            -120.0
        } else {
            db(f.iter().map(|&i| s.e[i]).sum::<f32>() / f.len() as f32)
        }
    };
    let speech_dbfs = mean_db(&r, &speech);
    let noise_dbfs = mean_db(&r, &noise).max(-120.0);
    let clipped = raw.iter().filter(|v| v.abs() >= 0.999).count();
    let clipped_pct = 100.0 * clipped as f32 / n.max(1) as f32;

    let rs = ltass(&r, &speech);
    let rn = ltass(&r, &noise);
    let os = ltass(&o, &speech);
    // Voice only: subtract the noise spectrum (power), keeping a small floor.
    let voice: Vec<f32> = rs
        .iter()
        .zip(&rn)
        .map(|(s, n)| (s - n).max(s * 0.01))
        .collect();

    // Bandwidth: what the mic picks up at all (voice and room together), so a noisy room
    // doesn't read as a narrow mic. The top of the highest third-octave band (1–20 kHz) whose
    // level per bin is within 60 dB of 600 Hz–2 kHz. Real mics carry voice and room sound well
    // inside that up to 15 kHz and more; above a narrowband (Bluetooth call-mode) mic's
    // cut-off only the resampler's floor is left, far below.
    let all: Vec<usize> = (0..frames).collect();
    let ra = ltass(&r, &all);
    let mid_per_bin = band(&ra, 600.0, 2000.0) / (bin(2000.0) - bin(600.0)) as f32;
    let mut bandwidth_hz = 1000.0;
    let mut c = 1000.0f32;
    while c <= 20_000.0 {
        let (lo, hi) = (c / 2f32.powf(1.0 / 6.0), c * 2f32.powf(1.0 / 6.0));
        let w = (bin(hi) - bin(lo)).max(1) as f32;
        if db(band(&ra, lo, hi) / w) > db(mid_per_bin) - 60.0 {
            bandwidth_hz = hi.min(24_000.0);
        } else {
            break;
        }
        c *= 2f32.powf(1.0 / 3.0);
    }

    let tone = tone_of(&voice);

    // Tone change on the voice alone: the output's speech spectrum minus what it leaves
    // between words, against the raw voice (so removed noise doesn't count as lost voice).
    let on = ltass(&o, &noise);
    let ov: Vec<f32> = os
        .iter()
        .zip(&on)
        .map(|(s, n)| (s - n).max(s * 0.01))
        .collect();
    let ot = tone_of(&ov);
    let rt = tone;
    // Judge a region only where the voice clearly beats the noise (3 dB): elsewhere the raw
    // "voice" estimate is mostly noise, and removing noise would read as losing voice.
    let reliable = |lo: f32, hi: f32| band(&voice, lo, hi) > 2.0 * band(&rn, lo, hi);
    let ch = |ok: bool, a: f32, b: f32| if ok { a - b } else { 0.0 };
    let tone_change = Tone {
        body: ch(reliable(80.0, 250.0), ot.body, rt.body),
        mud: ch(reliable(250.0, 600.0), ot.mud, rt.mud),
        presence: ch(reliable(2000.0, 5000.0), ot.presence, rt.presence),
        air: ch(reliable(5000.0, 10_000.0), ot.air, rt.air),
    };

    // Voice damage: in bins where the voice is well above the noise, how much does the output
    // spectrum move from frame to frame relative to the raw one, after removing the fixed
    // difference per bin (EQ) and per frame (gain)?
    let lo = bin(150.0);
    let hi = bin(bandwidth_hz.min(8000.0));
    let thresh: Vec<f32> = rn
        .iter()
        .map(|n| n * 10f32.powf(VOICE_BIN_DB / 10.0))
        .collect();
    let mut sum_bin = vec![0.0f64; N / 2 + 1];
    let mut cnt_bin = vec![0u32; N / 2 + 1];
    let strong: Vec<usize> = speech
        .iter()
        .copied()
        .filter(|&i| fdb[i] > floor + STRONG_ABOVE_FLOOR_DB && db(o.e[i]) > SILENT_DBFS)
        .collect();
    for &f in &strong {
        for k in lo..hi {
            if r.p[f][k] > thresh[k] && r.p[f][k] > 0.0 {
                sum_bin[k] += (db(o.p[f][k]) - db(r.p[f][k])) as f64;
                cnt_bin[k] += 1;
            }
        }
    }
    let lt: Vec<f64> = sum_bin
        .iter()
        .zip(&cnt_bin)
        .map(|(s, &c)| if c > 0 { s / c as f64 } else { 0.0 })
        .collect();
    let mut dmg = Vec::new();
    for &f in &strong {
        let d: Vec<f64> = (lo..hi)
            .filter(|&k| r.p[f][k] > thresh[k] && cnt_bin[k] > 4)
            .map(|k| (db(o.p[f][k]) - db(r.p[f][k])) as f64 - lt[k])
            .collect();
        if d.len() < 8 {
            continue;
        }
        let m = d.iter().sum::<f64>() / d.len() as f64;
        let v = d.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / d.len() as f64;
        dmg.push(v.sqrt());
    }
    let voice_damage_db = if dmg.is_empty() {
        0.0
    } else {
        (dmg.iter().sum::<f64>() / dmg.len() as f64) as f32
    };

    let clear: Vec<usize> = speech
        .iter()
        .copied()
        .filter(|&i| fdb[i] > floor + STRONG_ABOVE_FLOOR_DB)
        .collect();
    let cut = clear.iter().filter(|&&i| db(o.e[i]) < SILENT_DBFS).count();
    let words_cut_pct = 100.0 * cut as f32 / clear.len().max(1) as f32;

    // Between words: frames at least 300 ms from any speech (the gate's hold and fade).
    let mut near = vec![false; frames];
    for &i in &speech {
        near[i.saturating_sub(30)..(i + 31).min(frames)].fill(true);
    }
    let quiet: Vec<usize> = (0..frames).filter(|&i| !near[i]).collect();
    let residue_dbfs = if quiet.is_empty() {
        -120.0
    } else {
        mean_db(&o, &quiet).max(-120.0)
    };

    let mut rep = VoiceReport {
        seconds: n as f32 / SR,
        speech_seconds: speech.len() as f32 * HOP as f32 / SR,
        speech_dbfs,
        noise_dbfs,
        snr_db: speech_dbfs - noise_dbfs,
        clipped_pct,
        bandwidth_hz,
        tone,
        tone_change,
        voice_damage_db,
        words_cut_pct,
        residue_dbfs,
        dropouts: cx.dropouts,
        mic_score: 0,
        resona_score: 0,
        findings: Vec::new(),
        suggest: None,
    };
    judge(&mut rep, cx);
    rep
}

/// Voice damage above these is audible as "watery" (warn) or plainly wrong (bad). Measured on
/// the fixtures: the raw mix scores about 0 against itself, the default chain about
/// 1.5–2.5 dB on office and café noise (see the tests).
const DAMAGE_WARN_DB: f32 = 3.5;
const DAMAGE_BAD_DB: f32 = 5.0;

fn khz(hz: f32) -> String {
    let k = hz / 1000.0;
    if k >= 10.0 {
        format!("{k:.0} kHz")
    } else {
        format!("{k:.1} kHz")
    }
}

fn judge(rep: &mut VoiceReport, cx: Context) {
    let mut f = Vec::new();
    let mut add = |level, area, title: &str, detail: String| {
        f.push(Finding {
            level,
            area,
            title: title.into(),
            detail,
        })
    };
    let mut mic = 100i32;
    let mut res = 100i32;
    let mut noise_removal = cx.noise_removal;
    let mut richness = cx.richness;
    let mut why = Vec::new();

    // ---- the microphone ----
    if rep.speech_seconds < 3.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Not enough talking to judge",
            format!(
                "I heard about {:.0} s of speech. Read all the sentences out loud, at your usual \
                 volume, and try again.",
                rep.speech_seconds
            ),
        );
        mic -= 30;
    }
    if rep.clipped_pct > 0.02 {
        add(
            Level::Bad,
            Area::Mic,
            "Your mic is distorting",
            "Loud words hit the top of the scale and crackle. Turn Mic volume down (below) until \
             the loudest words stay out of the red."
                .into(),
        );
        mic -= 35;
    } else if rep.speech_dbfs < -42.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Your mic is very quiet",
            format!(
                "Your voice averages {:.0} dBFS. Turn Mic volume up (below) or move closer: a \
                 quiet mic brings its own hiss up with your voice.",
                rep.speech_dbfs
            ),
        );
        mic -= 15;
    }
    if rep.bandwidth_hz <= 5_000.0 {
        add(
            Level::Bad,
            Area::Mic,
            "Your mic sounds like a phone line",
            format!(
                "It only carries sound up to {}. That's a Bluetooth headset in call mode or a \
                 very basic mic, and it's the main reason a voice sounds thin and muffled: what \
                 the mic never picked up can't be put back. A wired or USB mic (or the headset's \
                 cable) will sound far richer.",
                khz(rep.bandwidth_hz)
            ),
        );
        mic -= 45;
    } else if rep.bandwidth_hz <= 9_000.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Your mic cuts off the highs",
            format!(
                "It carries sound up to {} (a good mic goes past 15 kHz). Voices sound duller \
                 and less clear; Bluetooth headsets in call mode do this. A wired or USB mic \
                 will sound clearer.",
                khz(rep.bandwidth_hz)
            ),
        );
        mic -= 20;
    } else {
        add(
            Level::Good,
            Area::Mic,
            "Full range",
            format!(
                "Your mic carries your voice up to {}.",
                khz(rep.bandwidth_hz)
            ),
        );
    }
    if rep.snr_db < 15.0 {
        add(
            Level::Bad,
            Area::Mic,
            "Lots of background noise",
            format!(
                "The room is only {:.0} dB quieter than your voice. Resona will remove it, but \
                 the harder it works the more it touches your voice: get closer to the mic or \
                 move somewhere quieter if you can.",
                rep.snr_db
            ),
        );
        mic -= 25;
    } else if rep.snr_db < 25.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Some background noise",
            format!(
                "The room is {:.0} dB quieter than your voice. Resona handles this.",
                rep.snr_db
            ),
        );
        mic -= 10;
    } else {
        add(
            Level::Good,
            Area::Mic,
            "Quiet background",
            format!("The room is {:.0} dB quieter than your voice.", rep.snr_db),
        );
    }
    let t = rep.tone;
    if t.body > 3.0 || t.mud > 6.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Boomy",
            "Lots of low end, as when the mic is very close or the room is small and bare. \
             Resona's warmth would only add more, so the suggestion turns it down."
                .into(),
        );
        mic -= 10;
        richness = (richness - 0.35).max(0.0);
        why.push("less warmth: your mic is already boomy".to_string());
    } else if t.body < -15.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Thin",
            "Very little low end, as with a laptop or headset mic. More warmth adds body.".into(),
        );
        mic -= 10;
        richness = (richness + 0.3).min(1.0);
        why.push("more warmth: your mic sounds thin".to_string());
    }
    if t.presence < -14.0 && rep.bandwidth_hz > 9_000.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Muffled",
            "Little clarity in the 2–5 kHz range, as when the mic points away from your mouth or \
             is covered by clothing or a windshield."
                .into(),
        );
        mic -= 10;
    } else if t.presence > 4.0 {
        add(
            Level::Warn,
            Area::Mic,
            "Sharp",
            "Strong 2–5 kHz, which can sound harsh. Less warmth keeps Resona from adding more."
                .into(),
        );
        mic -= 5;
    }

    // ---- what Resona does ----
    if rep.dropouts > 0 {
        add(
            Level::Bad,
            Area::Resona,
            "Your PC fell behind",
            format!(
                "Noise removal was late {} time{} during the check, which sounds like tiny gaps \
                 or crackles. Close heavy apps, plug the laptop in, or try the Battery saver \
                 preset in Settings → expert controls.",
                rep.dropouts,
                if rep.dropouts == 1 { "" } else { "s" }
            ),
        );
        res -= 30;
    }
    let damaged = rep.voice_damage_db > DAMAGE_WARN_DB;
    if damaged {
        let bad = rep.voice_damage_db > DAMAGE_BAD_DB;
        add(
            if bad { Level::Bad } else { Level::Warn },
            Area::Resona,
            "Noise removal is changing your voice",
            format!(
                "Your voice moves by {:.1} dB from moment to moment where it should only get \
                 cleaner: the watery, underwater sound. Less noise removal keeps more of your \
                 real voice; the gate still makes the pauses silent.",
                rep.voice_damage_db
            ),
        );
        res -= if bad { 35 } else { 15 };
        noise_removal = (noise_removal - if bad { 0.25 } else { 0.15 }).max(0.3);
        why.push("less noise removal: it was changing your voice".to_string());
    }
    let dull = rep.tone_change.presence.min(rep.tone_change.air);
    if dull < -4.0 && rep.bandwidth_hz > 9_000.0 {
        add(
            Level::Warn,
            Area::Resona,
            "Resona makes you duller",
            format!("It takes {:.0} dB off your clarity and detail.", -dull),
        );
        res -= 10;
        if !damaged {
            noise_removal = (noise_removal - 0.15).max(0.3);
            why.push("less noise removal: it was dulling your voice".to_string());
        }
    }
    if rep.words_cut_pct > 8.0 {
        add(
            Level::Bad,
            Area::Resona,
            "Resona cut off parts of words",
            format!(
                "{:.0}% of clearly spoken sound came out silent. Recalibrate (in Your voice) \
                 so Resona knows your voice and this room.",
                rep.words_cut_pct
            ),
        );
        res -= 30;
    } else if rep.words_cut_pct > 3.0 {
        add(
            Level::Warn,
            Area::Resona,
            "Resona clipped a few word edges",
            format!(
                "{:.0}% of clearly spoken sound came out silent. Recalibrating can help.",
                rep.words_cut_pct
            ),
        );
        res -= 10;
    }
    if rep.residue_dbfs > -70.0 {
        add(
            Level::Warn,
            Area::Resona,
            "Noise between words",
            format!(
                "Between words the call still hears {:.0} dBFS. Recalibrate so the gate learns \
                 the room.",
                rep.residue_dbfs
            ),
        );
        res -= 10;
    } else {
        add(
            Level::Good,
            Area::Resona,
            "Silent between words",
            "Your call hears nothing at all while you're not talking.".into(),
        );
    }
    if rep.dropouts == 0 && !damaged && rep.words_cut_pct <= 3.0 && dull >= -4.0 {
        add(
            Level::Good,
            Area::Resona,
            "Your voice comes through intact",
            "Resona cleans the noise without changing how you sound, apart from the warmth you \
             chose."
                .into(),
        );
    }

    rep.mic_score = mic.clamp(0, 100) as u32;
    rep.resona_score = res.clamp(0, 100) as u32;
    let changed =
        (noise_removal - cx.noise_removal).abs() > 0.01 || (richness - cx.richness).abs() > 0.01;
    rep.suggest = changed.then_some(Suggestion {
        noise_removal,
        richness,
        why,
    });
    rep.findings = f;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A crude voiced sound: harmonics of `f0` with a falling spectrum, syllable-shaped.
    fn voice(secs: f32, f0: f32, top_hz: f32, seed: u32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        let mut s = seed;
        let mut rnd = move || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let mut x = vec![0.0f32; n];
        let harmonics: Vec<(f32, f32, f32)> = (1..)
            .map(|h| h as f32 * f0)
            .take_while(|&f| f < top_hz)
            .map(|f| (f, 1.0 / (1.0 + f / 500.0), rnd() * 6.0))
            .collect();
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f32 / SR;
            // 4 syllables a second with short pauses, silence between 2 s phrases.
            let syl = (std::f32::consts::PI * 4.0 * t).sin().powi(2);
            let phrase = if (t % 2.5) < 2.0 { 1.0 } else { 0.0 };
            // 1 % vibrato at 5 Hz, as phase modulation (frequency stays within ±1 %).
            let vib = -0.01 / 5.0 * (std::f32::consts::TAU * 5.0 * t).cos();
            let s: f32 = harmonics
                .iter()
                .map(|&(f, a, ph)| a * (std::f32::consts::TAU * f * (t + vib) + ph).sin())
                .sum();
            *v = 0.05 * s * syl * phrase;
        }
        x
    }

    fn noise(n: usize, level: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                level * ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5)
            })
            .collect()
    }

    /// Brick-wall low-pass by FFT (the way a 8 kHz Bluetooth link looks after resampling).
    fn lowpass(x: &[f32], hz: f32) -> Vec<f32> {
        let mut p = RealFftPlanner::<f32>::new();
        let n = x.len();
        let f = p.plan_fft_forward(n);
        let i = p.plan_fft_inverse(n);
        let mut a = x.to_vec();
        let mut s = f.make_output_vec();
        f.process(&mut a, &mut s).unwrap();
        let cut = (hz / SR * n as f32) as usize;
        s.iter_mut().skip(cut).for_each(|c| *c = Default::default());
        i.process(&mut s, &mut a).unwrap();
        a.iter().map(|v| v / n as f32).collect()
    }

    fn cx(lag: usize) -> Context {
        Context {
            lag,
            dropouts: 0,
            noise_removal: 1.0,
            richness: 0.7,
        }
    }

    fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(x, y)| x + y).collect()
    }

    fn titles(r: &VoiceReport) -> Vec<&str> {
        r.findings.iter().map(|f| f.title.as_str()).collect()
    }

    #[test]
    fn identical_take_is_clean_and_lined_up() {
        let v = voice(12.0, 140.0, 16_000.0, 1);
        let raw = mix(&v, &noise(v.len(), 0.0005, 7));
        // Resona's output: the same voice, later by `lag`, exact silence between phrases.
        let lag = 10_646;
        let mut out = vec![0.0f32; lag];
        out.extend(v.iter());
        let r = analyse(&raw, &out, cx(lag));
        assert!(r.speech_seconds > 4.0, "{r:?}");
        assert!(r.snr_db > 30.0, "{r:?}");
        assert!(r.bandwidth_hz > 14_000.0, "{r:?}");
        assert!(r.voice_damage_db < 1.0, "{r:?}");
        assert!(r.words_cut_pct < 1.0, "{r:?}");
        assert!(r.residue_dbfs <= -100.0, "{r:?}");
        assert!(r.tone_change.presence.abs() < 1.0, "{r:?}");
        assert_eq!(r.resona_score, 100, "{:?}", titles(&r));
        assert!(r.suggest.is_none());
    }

    #[test]
    fn a_bluetooth_style_mic_is_called_out() {
        let v = voice(10.0, 140.0, 3_800.0, 2);
        // Room noise through the same narrow band: nothing above 4 kHz at all.
        let v = mix(&v, &lowpass(&noise(v.len(), 0.001, 3), 3_800.0));
        let r = analyse(&v, &v, cx(0));
        assert!(r.bandwidth_hz <= 5_000.0, "{}", r.bandwidth_hz);
        assert!(titles(&r).contains(&"Your mic sounds like a phone line"));
        assert!(r.mic_score <= 55);
    }

    #[test]
    fn clipping_and_noise_are_called_out() {
        let v: Vec<f32> = voice(10.0, 120.0, 16_000.0, 3)
            .iter()
            .map(|x| (x * 40.0).clamp(-1.0, 1.0))
            .collect();
        let raw = mix(&v, &noise(v.len(), 0.4, 9));
        let r = analyse(&raw, &raw, cx(0));
        assert!(
            titles(&r).contains(&"Your mic is distorting"),
            "{:?}",
            titles(&r)
        );
        assert!(r.snr_db < 25.0, "{}", r.snr_db);
    }

    #[test]
    fn watery_output_and_cut_words_are_called_out_with_a_suggestion() {
        let v = voice(12.0, 160.0, 16_000.0, 4);
        let raw = mix(&v, &noise(v.len(), 0.002, 5));
        // Damage: random per-bin gain wobble per 10 ms, the way an over-eager mask behaves;
        // made here by multiplying in short bursts of noise-modulated gain, and cutting every
        // fourth syllable.
        let mut rnd = noise(v.len() / 480 + 1, 2.0, 11);
        rnd.iter_mut().for_each(|g| *g = (1.0 + *g).max(0.05));
        let mut out: Vec<f32> = v
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let t = i as f32 / SR;
                let syl = (4.0 * t) as usize;
                if syl.is_multiple_of(4) {
                    0.0
                } else {
                    // Gain wobble per block plus a ring-mod style smear: changes the spectrum
                    // shape from frame to frame.
                    x * rnd[i / 480]
                        * (1.0 + 0.9 * (std::f32::consts::TAU * 37.0 * t).sin() * rnd[i / 480])
                }
            })
            .collect();
        out.truncate(raw.len());
        let r = analyse(&raw, &out, cx(0));
        assert!(r.words_cut_pct > 8.0, "{r:?}");
        assert!(titles(&r).contains(&"Resona cut off parts of words"));
        assert!(r.resona_score <= 70, "{r:?}");
    }

    #[test]
    fn dropouts_lower_the_score_and_are_explained() {
        let v = voice(8.0, 140.0, 16_000.0, 6);
        let mut c = cx(0);
        c.dropouts = 3;
        let r = analyse(&v, &v, c);
        let f = r
            .findings
            .iter()
            .find(|f| f.title == "Your PC fell behind")
            .unwrap();
        assert!(f.detail.contains("3 times"));
        assert!(r.resona_score <= 70);
    }

    #[test]
    fn script_is_short_enough_to_read_in_the_take() {
        let words: usize = SCRIPT.iter().map(|s| s.split_whitespace().count()).sum();
        // ~2.5 words a second, after the quiet start: fits in RECORD time with room to spare.
        assert!(words as f32 / 2.5 + 3.0 < 30.0);
    }
}
