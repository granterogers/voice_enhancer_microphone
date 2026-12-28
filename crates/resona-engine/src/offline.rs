//! Offline (file-to-file) processing and latency measurement, shared by the CLI and tests.

use crate::engine::{create, Engine};
use crate::ml::MlMode;
use crate::params::EngineParams;
use resona_ai::HOP;

/// Process a whole 48 kHz mono buffer. The output is trimmed by the engine latency so it lines up
/// sample-for-sample with the input. Uses the deterministic `Sync` ML mode.
pub fn process_buffer(
    params: EngineParams,
    input: &[f32],
    calibrated_floor_db: Option<f32>,
) -> anyhow::Result<(Vec<f32>, Engine)> {
    let (mut e, _c) = create(params, MlMode::Sync, true)?;
    if let Some(f) = calibrated_floor_db {
        e.calibrate_floor(f);
    }
    let lat = e.latency();
    let total = input.len() + lat;
    let blocks = total.div_ceil(HOP);
    let mut out = Vec::with_capacity(blocks * HOP);
    let mut inb = [0.0f32; HOP];
    let mut outb = [0.0f32; HOP];
    for b in 0..blocks {
        for (i, v) in inb.iter_mut().enumerate() {
            *v = *input.get(b * HOP + i).unwrap_or(&0.0);
        }
        e.process_block(&inb, &mut outb);
        out.extend_from_slice(&outb);
    }
    let aligned = out[lat..lat + input.len()].to_vec();
    Ok((aligned, e))
}

/// Measure the in-engine latency with a click train (correlation peak), using parameters that
/// keep clicks audible (denoiser attenuation limit 10 dB, gate disabled).
pub fn measure_latency(mut params: EngineParams) -> anyhow::Result<(usize, usize)> {
    params.atten_limit_db = 10.0;
    params.gate.enabled = false;
    let (mut e, _c) = create(params, MlMode::Sync, false)?;
    let reported = e.latency();
    let n = HOP * 300;
    let mut x = vec![0.0f32; n];
    for k in 0..20 {
        let at = HOP * 50 + k * 4321;
        for j in 0..48 {
            x[at + j] = (j as f32 * 1.3).sin() * 0.3 * (-(j as f32) / 12.0).exp();
        }
    }
    let mut y = vec![0.0f32; n];
    for (i, o) in x.chunks(HOP).zip(y.chunks_mut(HOP)) {
        e.process_block(i, o);
    }
    // Cross-correlation over the impulses only (x is zero elsewhere), up to 400 ms of lag.
    let taps: Vec<(usize, f64)> = x
        .iter()
        .enumerate()
        .filter(|(_, v)| **v != 0.0)
        .map(|(i, v)| (i, *v as f64))
        .collect();
    let mut best = (0usize, f64::MIN);
    for lag in 0..(HOP * 40) {
        let c: f64 = taps
            .iter()
            .filter(|(i, _)| i + lag < n)
            .map(|(i, v)| v * y[i + lag] as f64)
            .sum();
        if c > best.1 {
            best = (lag, c);
        }
    }
    Ok((best.0, reported))
}

/// An engine plus its controller for offline runs that need calibration or status.
pub struct OfflineSession {
    pub engine: Engine,
    pub controller: crate::engine::Controller,
}

impl OfflineSession {
    pub fn new(params: EngineParams, with_vad: bool) -> anyhow::Result<Self> {
        let (engine, controller) = create(params, MlMode::Sync, with_vad)?;
        Ok(Self { engine, controller })
    }

    /// Run the product's Calibrate flow, silence step only (3 s of `noise`), discarding the output.
    pub fn calibrate(&mut self, noise: &[f32]) {
        self.run_calibration(noise, None);
    }

    /// Run both Calibrate steps: 3 s of `noise` (the user is silent), then `speech` (the user says
    /// a sentence in the same room) followed by `noise` until the step notices they've stopped.
    /// Returns the suggested input trim (dB).
    pub fn calibrate_with_speech(&mut self, noise: &[f32], speech: &[f32]) -> f32 {
        self.run_calibration(noise, Some(speech));
        self.controller.status().calib_suggested_trim_db
    }

    fn run_calibration(&mut self, noise: &[f32], speech: Option<&[f32]>) {
        use crate::engine::CalibrationPhase;
        self.controller.start_calibration(speech.is_none());
        let mut out = [0.0f32; HOP];
        let mut i = 0;
        let mut speech_from = None;
        loop {
            let phase = self.controller.status().calibration;
            if phase == CalibrationPhase::Done || i > 4000 {
                break;
            }
            let mut blk = [0.0f32; HOP];
            for (k, v) in blk.iter_mut().enumerate() {
                let n = i * HOP + k;
                let room = noise.get(n % noise.len().max(1)).copied().unwrap_or(0.0);
                *v = match (phase, speech) {
                    // The sentence once (in the room), then the room again.
                    (CalibrationPhase::Speech, Some(s)) => {
                        let from = *speech_from.get_or_insert(i * HOP);
                        s.get(n - from).copied().unwrap_or(room)
                    }
                    _ => room,
                };
            }
            self.engine.process_block(&blk, &mut out);
            i += 1;
        }
    }

    /// Process `input`; returns latency-aligned output and the gate state per block.
    pub fn process(&mut self, input: &[f32]) -> (Vec<f32>, Vec<resona_dsp::gate::GateState>) {
        let lat = self.engine.latency();
        let total = input.len() + lat;
        let blocks = total.div_ceil(HOP);
        let mut out = Vec::with_capacity(blocks * HOP);
        let mut states = Vec::with_capacity(blocks);
        let mut inb = [0.0f32; HOP];
        let mut outb = [0.0f32; HOP];
        for b in 0..blocks {
            for (i, v) in inb.iter_mut().enumerate() {
                *v = *input.get(b * HOP + i).unwrap_or(&0.0);
            }
            self.engine.process_block(&inb, &mut outb);
            out.extend_from_slice(&outb);
            states.push(self.engine.gate_state());
        }
        (out[lat..lat + input.len()].to_vec(), states)
    }
}
