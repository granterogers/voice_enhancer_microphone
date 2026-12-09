//! RNNoise ("Battery saver") via `nnnoiseless`.

use crate::{Denoiser, HOP};
use nnnoiseless::DenoiseState;

pub struct RnnoiseDenoiser {
    st: Box<DenoiseState<'static>>,
    tmp_in: [f32; HOP],
    tmp_out: [f32; HOP],
    // Dry signal delayed by the model latency, for the attenuation limit mix.
    dry: [f32; HOP],
    lim: f32,
    pub last_vad: f32,
}

impl Default for RnnoiseDenoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl RnnoiseDenoiser {
    pub fn new() -> Self {
        Self {
            st: DenoiseState::new(),
            tmp_in: [0.0; HOP],
            tmp_out: [0.0; HOP],
            dry: [0.0; HOP],
            lim: 10f32.powf(-35.0 / 20.0),
            last_vad: 0.0,
        }
    }
}

impl Denoiser for RnnoiseDenoiser {
    fn name(&self) -> &'static str {
        "rnnoise"
    }
    fn process(&mut self, hop: &mut [f32]) {
        debug_assert_eq!(hop.len(), DenoiseState::FRAME_SIZE);
        for (d, s) in self.tmp_in.iter_mut().zip(hop.iter()) {
            let s = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            *d = s * 32_767.0;
        }
        self.last_vad = self.st.process_frame(&mut self.tmp_out, &self.tmp_in);
        // RNNoise output lags input by exactly one hop; mix back the matching dry hop.
        for ((h, d), w) in hop
            .iter_mut()
            .zip(self.dry.iter_mut())
            .zip(self.tmp_out.iter())
        {
            let wet = w / 32_767.0;
            let dry = std::mem::replace(d, *h);
            let y = wet * (1.0 - self.lim) + dry * self.lim;
            *h = if y.is_finite() { y } else { 0.0 };
        }
    }
    fn latency(&self) -> usize {
        HOP
    }
    fn set_attenuation_limit_db(&mut self, db: f32) {
        self.lim = 10f32.powf(-db.clamp(10.0, 100.0) / 20.0);
    }
    fn realtime_safe(&self) -> bool {
        true
    }
    fn reset(&mut self) {
        self.st = DenoiseState::new();
        self.dry = [0.0; HOP];
    }
}
