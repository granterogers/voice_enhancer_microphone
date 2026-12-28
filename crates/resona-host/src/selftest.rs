//! `--self-test`: proves an installed build works without needing a microphone. Loads the real
//! models, runs the full engine through the virtual backend (clock drift + jitter), and on Windows
//! checks that WASAPI enumeration works. Exit code 0 = pass.

use resona_engine::{AudioBackend, EngineParams, MlMode, SimConfig, VirtualBackend};

pub struct Report {
    pub pass: bool,
    pub lines: Vec<String>,
}

pub fn run(seconds: f64) -> Report {
    let mut lines = vec![format!("Resona {} self-test", env!("CARGO_PKG_VERSION"))];
    let mut pass = true;
    match engine_check(seconds) {
        Ok((ok, msg)) => {
            pass &= ok;
            lines.push(msg);
        }
        Err(e) => {
            pass = false;
            lines.push(format!("engine: FAIL — {e:#}"));
        }
    }
    match speaker_check() {
        Ok((ok, msg)) => {
            pass &= ok;
            lines.push(msg);
        }
        Err(e) => {
            pass = false;
            lines.push(format!("speaker model: FAIL — {e:#}"));
        }
    }
    let (ok, msg) = devices_check();
    pass &= ok;
    lines.push(msg);
    lines.push(if pass {
        "RESULT: PASS".into()
    } else {
        "RESULT: FAIL".into()
    });
    Report { pass, lines }
}

fn engine_check(seconds: f64) -> anyhow::Result<(bool, String)> {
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
    Ok((
        ok,
        format!(
            "engine: {} — {:.0} s simulated, underruns {}, output rms {:.4}, latency {:.1} ms, denoiser {:?}, ML: {}",
            if ok { "PASS" } else { "FAIL" },
            seconds,
            stats.adapter.underruns,
            vb.rendered_rms,
            st.latency_ms,
            st.denoiser,
            st.ml_decision
        ),
    ))
}

/// "Only my voice": the speaker model loads and turns a second of voice into a unit embedding.
fn speaker_check() -> anyhow::Result<(bool, String)> {
    use resona_ai::speaker::{SpeakerEmbedder, SPK_RATE};
    let t0 = std::time::Instant::now();
    let mut e = SpeakerEmbedder::new()?;
    let pcm: Vec<f32> = (0..SPK_RATE)
        .map(|i| 0.3 * resona_engine::testsig::voice_like(i as f64 / SPK_RATE as f64) as f32)
        .collect();
    let emb = e.embed(&pcm)?;
    let norm = emb.iter().map(|v| v * v).sum::<f32>().sqrt();
    let ok = emb.iter().all(|v| v.is_finite()) && (norm - 1.0).abs() < 1e-3;
    Ok((
        ok,
        format!(
            "speaker model: {} — embedding norm {norm:.3}, {:.0} ms",
            if ok { "PASS" } else { "FAIL" },
            t0.elapsed().as_secs_f64() * 1000.0
        ),
    ))
}

#[cfg(windows)]
fn devices_check() -> (bool, String) {
    use resona_wasapi::win;
    match (win::capture_endpoints(), win::render_endpoints()) {
        (Ok(c), Ok(r)) => (
            true,
            format!(
                "devices: PASS — {} microphone(s), {} output(s), VB-CABLE {}",
                c.len(),
                r.len(),
                if win::vb_cable_render().ok().flatten().is_some() {
                    "present"
                } else {
                    "not installed"
                }
            ),
        ),
        (Err(e), _) | (_, Err(e)) => (false, format!("devices: FAIL — {e:#}")),
    }
}

#[cfg(not(windows))]
fn devices_check() -> (bool, String) {
    (true, "devices: SKIP — not Windows".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes_with_rnnoise_free_default() {
        // Default params use DFN3-LL; skip when the model archives aren't fetched (unit-test runs).
        if !resona_ai::models::available("DeepFilterNet3_ll_onnx.tar.gz") {
            eprintln!("skipped: DFN3-LL model not fetched");
            return;
        }
        // 1 s, as the updater runs the downloaded build's self-test (update.rs).
        let r = super::run(1.0);
        assert!(r.pass, "{}", r.lines.join("\n"));
    }
}
