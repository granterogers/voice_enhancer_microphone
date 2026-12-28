//! `resona-cli`: offline tool for processing, evaluation, benchmarking and demo rendering.

mod eval;
mod fixtures;
mod metrics;
mod wav;

use clap::{Parser, Subcommand};
use resona_ai::bench::Timing;
use resona_engine::offline::OfflineSession;
use resona_engine::{builtin_presets, EngineParams, Preset};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "resona-cli", version, about = "Resona offline tool")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Process a WAV file through the full chain.
    Process {
        input: PathBuf,
        output: PathBuf,
        /// Built-in preset id (see `presets`) or a path to a preset JSON file.
        #[arg(long, default_value = "quiet-room")]
        preset: String,
        /// Calibrate the gate on the first N seconds of the input (should be silence).
        #[arg(long)]
        calibrate_secs: Option<f32>,
    },
    /// The app's voice check on files: how good is the mic, and what does Resona do to the voice?
    /// Give the raw mic recording; Resona processes it (or pass `--processed` for a take that
    /// already went through Resona, lined up with the raw one). Prints the report as JSON.
    VoiceCheck {
        raw: PathBuf,
        #[arg(long)]
        processed: Option<PathBuf>,
        #[arg(long, default_value = "quiet-room")]
        preset: String,
        /// Calibrate on the first N seconds (should be the room without talking).
        #[arg(long, default_value_t = 2.0)]
        calibrate_secs: f32,
        /// Also write Resona's output here.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Voice ID: enrol a voice from WAVs, then score other WAVs against it (cosine similarity,
    /// per window and whole file), with timing.
    VoiceId {
        #[arg(long, required = true, num_args = 1..)]
        enrol: Vec<PathBuf>,
        #[arg(required = true)]
        test: Vec<PathBuf>,
        #[arg(long, default_value_t = 1.0)]
        window: f32,
    },
    /// Generate test fixtures (TTS speech + synthetic noise scenes + SNR mixes + manifest).
    GenFixtures {
        #[arg(long, default_value = "test-fixtures/generated/eval")]
        out: PathBuf,
        /// Directory with `speech_*.wav` / `babble_*.wav` from test-fixtures/generate.{sh,ps1}.
        #[arg(long)]
        tts: Option<PathBuf>,
    },
    /// Run quality/behaviour metrics; writes JSON + Markdown.
    Eval {
        #[arg(long, default_value = "test-fixtures/generated/eval")]
        fixtures: PathBuf,
        #[arg(long, default_value = "out/eval.json")]
        json: PathBuf,
        #[arg(long, default_value = "out/eval.md")]
        md: PathBuf,
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// Write a new baseline (current results minus margin) to this path.
        #[arg(long)]
        write_baseline: Option<PathBuf>,
        #[arg(long, default_value_t = 60.0)]
        timing_secs: f64,
        /// Exit non-zero if any check fails.
        #[arg(long)]
        strict: bool,
        /// Only evaluate mixes whose "<scene>_<snr>" contains this string (debugging).
        #[arg(long)]
        only: Option<String>,
        /// Preset to evaluate (built-in id or JSON path), or "auto": each scene with the preset a
        /// user would pick for it (Café for café, Quiet room otherwise).
        #[arg(long, default_value = "auto")]
        preset: String,
    },
    /// Per-preset block timing (p50/p99/max) and real-time factor.
    Bench {
        #[arg(long, default_value_t = 30.0)]
        seconds: f64,
        /// Also measure the real-time factor over this many minutes of audio (default preset).
        #[arg(long, default_value_t = 0.0)]
        rtf_minutes: f64,
        #[arg(long, default_value = "out/bench.json")]
        json: PathBuf,
        #[arg(long)]
        md: Option<PathBuf>,
        /// Fail if the default preset's p99 exceeds this (ms).
        #[arg(long)]
        max_p99_ms: Option<f64>,
    },
    /// Render the website's before/after demo clips and waveform peaks.
    Demo {
        #[arg(long, default_value = "test-fixtures/generated/eval")]
        fixtures: PathBuf,
        #[arg(long, default_value = "site/public/demo")]
        out: PathBuf,
    },
    /// Run the engine against the virtual backend; exit 0 on success.
    SelfTest {
        #[arg(long, default_value_t = 20.0)]
        seconds: f64,
        /// Windows: also run the real WASAPI backend (mic → engine → VB-CABLE) for this many
        /// seconds, if a microphone and VB-CABLE are present.
        #[arg(long)]
        wasapi: Option<f64>,
    },
    /// List audio devices (Windows) and whether VB-CABLE is installed.
    Devices,
    /// VB-CABLE tidy-up (Windows): `status`, `tidy` (rename to "Resona Microphone", turn the
    /// 16-channel device off) or `restore`. Exit 0 done, 3 not installed, 4 needs admin rights.
    Cable {
        #[arg(value_parser = ["status", "tidy", "restore"], default_value = "status")]
        action: String,
    },
    /// Print the built-in presets as JSON.
    Presets,
    /// Dump a per-block gate trace (CSV) for a WAV file (debugging).
    GateTrace {
        input: PathBuf,
        #[arg(long, default_value_t = 1.4)]
        calibrate_secs: f32,
        /// WAV whose first 3 s are used for Calibrate's speech step.
        #[arg(long)]
        calib_speech: Option<PathBuf>,
        #[arg(long, default_value = "quiet-room")]
        preset: String,
    },
}

fn load_preset(s: &str) -> anyhow::Result<EngineParams> {
    if let Some(p) = builtin_presets().into_iter().find(|p| p.id == s) {
        return Ok(p.params);
    }
    let text = std::fs::read_to_string(s)?;
    Ok(Preset::from_json(&text)?.params)
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Process {
            input,
            output,
            preset,
            calibrate_secs,
        } => {
            let p = load_preset(&preset)?;
            let x = wav::read_48k_mono(&input)?;
            let mut s = OfflineSession::new(p, true)?;
            if let Some(c) = calibrate_secs {
                let n = ((c * 48_000.0) as usize).min(x.len());
                s.calibrate(&x[..n]);
            }
            let t = Instant::now();
            let (y, _) = s.process(&x);
            wav::write_48k_mono(&output, &y)?;
            eprintln!(
                "processed {:.1} s in {:.2} s (RTF {:.3}), latency {:.1} ms",
                x.len() as f64 / 48_000.0,
                t.elapsed().as_secs_f64(),
                t.elapsed().as_secs_f64() / (x.len() as f64 / 48_000.0),
                s.engine.latency() as f64 / 48.0
            );
        }
        Cmd::VoiceId {
            enrol,
            test,
            window,
        } => {
            let to16 = |path: &PathBuf| -> anyhow::Result<Vec<f32>> {
                let x = wav::read_48k_mono(path)?;
                let mut d = resona_dsp::resample::Decimate3::new();
                let mut out = vec![0.0; x.len() / 3 + 160];
                let mut n = 0;
                for c in x.chunks_exact(480) {
                    n += d.process(c, &mut out[n..]);
                }
                out.truncate(n);
                Ok(out)
            };
            let mut emb = resona_ai::SpeakerEmbedder::new()?;
            let mut acc = vec![0.0f32; resona_ai::speaker::EMB_DIM];
            for p in &enrol {
                let e = emb.embed(&to16(p)?)?;
                acc.iter_mut().zip(e.iter()).for_each(|(a, b)| *a += b);
            }
            resona_ai::speaker::normalise(&mut acc);
            let w = (window * 16_000.0) as usize;
            for p in &test {
                let x = to16(p)?;
                let t = std::time::Instant::now();
                let whole = resona_ai::speaker::similarity(&acc, &emb.embed(&x)?);
                let tw = t.elapsed().as_secs_f64() * 1e3;
                let mut wins = Vec::new();
                let mut ms = 0.0;
                for c in x.chunks_exact(w) {
                    let t = std::time::Instant::now();
                    wins.push(resona_ai::speaker::similarity(&acc, &emb.embed(c)?));
                    ms += t.elapsed().as_secs_f64() * 1e3;
                }
                println!(
                    "{}: whole {whole:.3} ({tw:.1} ms) | {window} s windows {:?} ({:.1} ms each)",
                    p.display(),
                    wins.iter()
                        .map(|v| (v * 100.0).round() / 100.0)
                        .collect::<Vec<_>>(),
                    ms / wins.len().max(1) as f64
                );
            }
        }
        Cmd::VoiceCheck {
            raw,
            processed,
            preset,
            calibrate_secs,
            out,
        } => {
            let p = load_preset(&preset)?;
            let simple = p.simple();
            let x = wav::read_48k_mono(&raw)?;
            let y = match processed {
                Some(path) => wav::read_48k_mono(&path)?,
                None => {
                    let mut s = OfflineSession::new(p, true)?;
                    let n = ((calibrate_secs * 48_000.0) as usize).min(x.len());
                    if n > 0 {
                        s.calibrate(&x[..n]);
                    }
                    s.process(&x).0
                }
            };
            if let Some(o) = out {
                wav::write_48k_mono(&o, &y)?;
            }
            let rep = resona_engine::voicecheck::analyse(
                &x,
                &y,
                resona_engine::voicecheck::Context {
                    lag: 0,
                    dropouts: 0,
                    noise_removal: simple.noise_removal,
                    richness: simple.richness,
                },
            );
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        Cmd::GenFixtures { out, tts } => {
            let m = fixtures::generate(&out, tts.as_deref())?;
            eprintln!(
                "wrote {} mixes, {} utterances, {:.1} s each (speech: {}) to {}",
                m.mixes.len(),
                m.utterances.len(),
                m.duration_s,
                m.speech_source,
                out.display()
            );
        }
        Cmd::Eval {
            fixtures,
            json,
            md,
            baseline,
            write_baseline,
            timing_secs,
            strict,
            only,
            preset,
        } => {
            let b: Option<eval::Baseline> = match &baseline {
                Some(p) if p.exists() => Some(serde_json::from_str(&std::fs::read_to_string(p)?)?),
                _ => None,
            };
            let choice = if preset == "auto" {
                eval::PresetChoice::PerScene
            } else {
                eval::PresetChoice::All(load_preset(&preset)?)
            };
            let r = eval::run(&fixtures, &choice, b.as_ref(), timing_secs, only.as_deref())?;
            if let Some(d) = json.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(&json, serde_json::to_string_pretty(&r)?)?;
            let text = eval::markdown(&r);
            if let Some(d) = md.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(&md, &text)?;
            println!("{text}");
            if let Some(p) = write_baseline {
                let nb = eval::baseline_from(&r, 1.5);
                std::fs::write(&p, serde_json::to_string_pretty(&nb)?)?;
                eprintln!("wrote baseline {}", p.display());
            }
            if strict && !r.pass {
                anyhow::bail!("eval checks failed");
            }
        }
        Cmd::Bench {
            seconds,
            rtf_minutes,
            json,
            md,
            max_p99_ms,
        } => {
            let mut rows = Vec::new();
            let n_blocks = (seconds * 100.0) as usize;
            let mut noise = resona_engine::testsig::Noise::new(5);
            let input: Vec<f32> = (0..n_blocks * 480)
                .map(|i| {
                    resona_engine::testsig::voice_like(i as f64 / 48_000.0) as f32
                        + noise.white() * 0.02
                })
                .collect();
            for p in builtin_presets() {
                let mut s = match OfflineSession::new(p.params, true) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("skip {}: {e:#}", p.id);
                        continue;
                    }
                };
                let mut out = [0.0f32; 480];
                let mut times = Vec::with_capacity(n_blocks);
                for b in 0..n_blocks {
                    let t = Instant::now();
                    s.engine
                        .process_block(&input[b * 480..(b + 1) * 480], &mut out);
                    times.push(t.elapsed().as_secs_f64() * 1e3);
                }
                let t = Timing::from_samples(times[20.min(times.len())..].to_vec());
                eprintln!(
                    "{:<12} p50 {:.3} ms  p99 {:.3} ms  max {:.3} ms",
                    p.id, t.p50_ms, t.p99_ms, t.max_ms
                );
                rows.push(serde_json::json!({"preset": p.id, "name": p.name, "denoiser": p.params.denoiser.label(), "timing": t}));
            }
            let mut rtf = serde_json::Value::Null;
            if rtf_minutes > 0.0 {
                let mut s = OfflineSession::new(EngineParams::default(), true)?;
                let blocks = (rtf_minutes * 60.0 * 100.0) as usize;
                let mut out = [0.0f32; 480];
                let t = Instant::now();
                for b in 0..blocks {
                    let i = b % n_blocks;
                    s.engine
                        .process_block(&input[i * 480..(i + 1) * 480], &mut out);
                }
                let r = t.elapsed().as_secs_f64() / (rtf_minutes * 60.0);
                eprintln!("real-time factor over {rtf_minutes} min: {r:.4}");
                rtf = serde_json::json!({"minutes": rtf_minutes, "rtf": r});
            }
            let doc = serde_json::json!({"presets": rows, "rtf": rtf});
            if let Some(d) = json.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(&json, serde_json::to_string_pretty(&doc)?)?;
            if let Some(md) = md {
                let mut s = String::from("## Block timing per preset\n\n| Preset | Denoiser | p50 | p99 | max |\n|---|---|---:|---:|---:|\n");
                for r in doc["presets"].as_array().unwrap() {
                    let t = &r["timing"];
                    s += &format!(
                        "| {} | {} | {:.3} ms | {:.3} ms | {:.3} ms |\n",
                        r["name"].as_str().unwrap(),
                        r["denoiser"].as_str().unwrap(),
                        t["p50_ms"].as_f64().unwrap(),
                        t["p99_ms"].as_f64().unwrap(),
                        t["max_ms"].as_f64().unwrap()
                    );
                }
                if let Some(r) = doc["rtf"]["rtf"].as_f64() {
                    s += &format!(
                        "\nReal-time factor (default preset, {rtf_minutes} min): **{r:.4}**\n"
                    );
                }
                std::fs::write(md, s)?;
            }
            if let Some(max) = max_p99_ms {
                let p99 = doc["presets"][0]["timing"]["p99_ms"]
                    .as_f64()
                    .unwrap_or(f64::MAX);
                anyhow::ensure!(p99 <= max, "default preset p99 {p99:.3} ms > {max} ms");
            }
        }
        Cmd::Demo { fixtures, out } => {
            let man: fixtures::Manifest =
                serde_json::from_str(&std::fs::read_to_string(fixtures.join("manifest.json"))?)?;
            let mix = wav::read_48k_mono(&fixtures.join("mix_cafe_5db.wav"))?;
            let clean = wav::read_48k_mono(&fixtures.join(&man.clean))?;
            let noise: Vec<f32> = mix.iter().zip(&clean).map(|(a, b)| a - b).collect();
            let mut s = OfflineSession::new(EngineParams::default(), true)?;
            s.calibrate(&noise[..60_000.min(noise.len())]);
            // ~14 s window starting just before the 2nd utterance.
            let start = ((man.utterances.get(1).map(|u| u.onset_s).unwrap_or(1.0) - 0.8).max(0.0)
                * 48_000.0) as usize;
            let end = (start + 14 * 48_000).min(mix.len());
            // Process from the beginning so the state is warm, then cut the window.
            let (y, _) = s.process(&mix[..end]);
            let b = &y[start..end];
            // A fair A/B: play the unprocessed clip at the same integrated loudness as the
            // processed one, so "after" doesn't win just by being louder (peak-limited to -1 dBFS).
            let a_raw = &mix[start..end];
            let gain_db = metrics::integrated_lufs(b) - metrics::integrated_lufs(a_raw);
            let peak = a_raw.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
            let g = (10f64.powf(gain_db / 20.0) as f32).min(0.891 / peak);
            let a: Vec<f32> = a_raw.iter().map(|v| v * g).collect();
            let a = &a[..];
            wav::write_48k_mono(&out.join("before.wav"), a)?;
            wav::write_48k_mono(&out.join("after.wav"), b)?;
            let peaks = |x: &[f32]| -> Vec<f64> {
                let bins = 600;
                let w = x.len().div_ceil(bins);
                x.chunks(w)
                    .map(|c| {
                        let p = c.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
                        (p * 1000.0).round() / 1000.0
                    })
                    .collect()
            };
            let doc = serde_json::json!({
                "seconds": a.len() as f64 / 48_000.0,
                "scene": "Café, 5 dB SNR",
                "before": peaks(a),
                "after": peaks(b),
                "generated_by": format!("resona-cli {}", env!("CARGO_PKG_VERSION")),
            });
            std::fs::write(out.join("waveforms.json"), serde_json::to_string(&doc)?)?;
            eprintln!("wrote demo clips to {}", out.display());
        }
        Cmd::SelfTest { seconds, wasapi } => {
            let mut ok = self_test(seconds)?;
            if let Some(secs) = wasapi {
                ok &= wasapi_self_test(secs)?;
            }
            if !ok {
                std::process::exit(1);
            }
        }
        Cmd::Devices => devices()?,
        Cmd::Cable { action } => std::process::exit(cable(&action)?),
        Cmd::GateTrace {
            input,
            calibrate_secs,
            calib_speech,
            preset,
        } => {
            let x = wav::read_48k_mono(&input)?;
            let mut s = OfflineSession::new(load_preset(&preset)?, true)?;
            let n = ((calibrate_secs * 48_000.0) as usize).min(x.len());
            match calib_speech {
                Some(p) => {
                    let sp = wav::read_48k_mono(&p)?;
                    s.calibrate_with_speech(&x[..n], &sp[..sp.len().min(144_000)]);
                    eprintln!("talker {:?}", s.engine.talker_db());
                }
                None => s.calibrate(&x[..n]),
            }
            let mut m = s.controller.take_meters().expect("meters");
            while m.pop().is_ok() {}
            println!("t,state,vad,floor_db,denoised_db,gate_gain,talker_db");
            let mut out = [0.0f32; 480];
            for (b, blk) in x.chunks_exact(480).enumerate() {
                s.engine.process_block(blk, &mut out);
                while let Ok(f) = m.pop() {
                    println!(
                        "{:.2},{:?},{:.2},{:.1},{:.1},{:.3},{:.1}",
                        b as f64 * 0.01,
                        f.gate(),
                        f.vad,
                        f.noise_floor_db,
                        resona_dsp::lin_to_db(f.denoised_rms),
                        f.gate_gain,
                        s.engine.talker_db().unwrap_or(f32::NAN)
                    );
                }
            }
        }
        Cmd::Presets => {
            println!("{}", serde_json::to_string_pretty(&builtin_presets())?);
        }
    }
    Ok(())
}

/// Engine + virtual backend smoke test, shared semantics with the app's `--self-test`.
fn self_test(seconds: f64) -> anyhow::Result<bool> {
    use resona_engine::{AudioBackend, MlMode, SimConfig, VirtualBackend};
    let (mut engine, ctl) =
        resona_engine::create(EngineParams::self_test(), MlMode::Lockstep, true)?;
    let mut vb = VirtualBackend::new(SimConfig {
        duration_s: seconds,
        capture_ppm: 100.0,
        jitter_ms: 1.0,
        ..Default::default()
    });
    let stop = std::sync::atomic::AtomicBool::new(false);
    let stats = vb.run(&mut engine, &stop)?;
    let st = ctl.status();
    let ok =
        stats.adapter.underruns == 0 && vb.rendered_rms > 1e-4 && st.latency_ms <= 245.0 + 1e-3;
    println!(
        "self-test: {} — {:.0} s simulated, underruns {}, output rms {:.4}, latency {:.1} ms, ML: {}",
        if ok { "PASS" } else { "FAIL" },
        seconds,
        stats.adapter.underruns,
        vb.rendered_rms,
        st.latency_ms,
        st.ml_decision
    );
    Ok(ok)
}

#[cfg(windows)]
fn devices() -> anyhow::Result<()> {
    use resona_wasapi::win;
    println!("Microphones:");
    for e in win::capture_endpoints()? {
        println!(
            "  {} {}{}",
            if e.is_default { "*" } else { " " },
            e.name,
            if e.is_headphones { " (headset)" } else { "" }
        );
    }
    println!("Outputs:");
    for e in win::render_endpoints()? {
        println!(
            "  {} {}{}",
            if e.is_default { "*" } else { " " },
            e.name,
            if e.is_headphones { " (headphones)" } else { "" }
        );
    }
    match win::vb_cable_render()? {
        Some(e) => println!("VB-CABLE: found ({})", e.name),
        None => println!("VB-CABLE: not installed (https://vb-audio.com/Cable/)"),
    }
    for s in win::live_sessions()? {
        println!(
            "Live in: {} (pid {}, {})",
            s.app,
            s.pid,
            if s.active { "active" } else { "inactive" }
        );
    }
    Ok(())
}

#[cfg(windows)]
fn cable(action: &str) -> anyhow::Result<i32> {
    use resona_wasapi::win::{self, TidyOutcome};
    let outcome = match action {
        "tidy" => Some(win::tidy_vb_cable()?),
        "restore" => Some(win::restore_vb_cable()?),
        _ => None,
    };
    let s = win::cable_state()?;
    println!(
        "VB-CABLE installed: {}, named for Resona: {}",
        s.installed, s.tidy
    );
    for line in win::cable_report()? {
        println!("  {line}");
    }
    Ok(match outcome {
        None | Some(TidyOutcome::Done) => 0,
        Some(TidyOutcome::NotInstalled) => {
            println!("VB-CABLE isn't installed");
            3
        }
        Some(TidyOutcome::NeedsAdmin) => {
            println!("Windows needs admin rights for this");
            4
        }
    })
}

#[cfg(not(windows))]
fn cable(_action: &str) -> anyhow::Result<i32> {
    println!("VB-CABLE is Windows only.");
    Ok(3)
}

#[cfg(not(windows))]
fn devices() -> anyhow::Result<()> {
    println!("Device listing is only available on Windows (WASAPI).");
    Ok(())
}

/// Run the real WASAPI pipeline for `secs` seconds. Skips (passes) when the machine has no
/// microphone or no VB-CABLE, as on CI runners without audio hardware.
#[cfg(windows)]
fn wasapi_self_test(secs: f64) -> anyhow::Result<bool> {
    use resona_engine::{AudioBackend, MlMode};
    use resona_wasapi::{win, WasapiConfig};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let mics = win::capture_endpoints().unwrap_or_default();
    let cable = win::vb_cable_render().ok().flatten();
    if mics.is_empty() || cable.is_none() {
        println!(
            "wasapi self-test: SKIP — {} microphone(s), VB-CABLE {}",
            mics.len(),
            if cable.is_some() {
                "present"
            } else {
                "missing"
            }
        );
        return Ok(true);
    }
    let (mut engine, ctl) = resona_engine::create(EngineParams::default(), MlMode::Auto, true)?;
    let mut be = win::WasapiBackend::new(WasapiConfig::default());
    let shared = be.shared();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let timer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
        s2.store(true, Ordering::Release);
    });
    let stats = be.run(&mut engine, &stop)?;
    let _ = timer.join();
    let st = ctl.status();
    let ok = stats.adapter.blocks > (secs * 50.0) as u64 && stats.adapter.underruns <= 2;
    println!(
        "wasapi self-test: {} — {} → {}, {} blocks, underruns {}, overruns {}, low-latency capture {} / render {}, engine latency {:.1} ms, ML: {}",
        if ok { "PASS" } else { "FAIL" },
        shared.capture_name.lock().unwrap(),
        shared.render_name.lock().unwrap(),
        stats.adapter.blocks,
        stats.adapter.underruns,
        stats.adapter.overruns,
        shared.capture_low_latency.load(Ordering::Relaxed),
        shared.render_low_latency.load(Ordering::Relaxed),
        st.latency_ms,
        st.ml_decision
    );
    Ok(ok)
}

#[cfg(not(windows))]
fn wasapi_self_test(_secs: f64) -> anyhow::Result<bool> {
    println!("wasapi self-test: SKIP — not Windows");
    Ok(true)
}
