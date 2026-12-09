//! Per-block meter frames, published lock-free to the UI.

use resona_dsp::gate::GateState;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct MeterFrame {
    pub in_peak: f32,
    pub in_rms: f32,
    pub out_peak: f32,
    pub out_rms: f32,
    /// Compressor + limiter + de-esser gain reduction, positive dB.
    pub comp_gr_db: f32,
    pub limiter_gr_db: f32,
    pub deesser_gr_db: f32,
    pub gate_gain: f32,
    pub gate_state: u8,
    pub vad: f32,
    pub noise_floor_db: f32,
    pub leveler_db: f32,
    /// RMS after the denoiser (what the gate's detector sees).
    pub denoised_rms: f32,
}

impl MeterFrame {
    pub fn gate(&self) -> GateState {
        GateState::from_u8(self.gate_state)
    }
}
