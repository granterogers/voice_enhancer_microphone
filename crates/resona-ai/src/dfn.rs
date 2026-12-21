//! DeepFilterNet3 via libDF's tract backend.

use crate::{models, Denoiser, HOP};
use anyhow::Context;
use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::Array2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DfnVariant {
    /// DeepFilterNet3_ll: zero look-ahead.
    LowLatency,
    /// DeepFilterNet3: two frames (20 ms) of look-ahead, best quality.
    Standard,
}

/// DeepFilterNet's post-filter strength (`deepFilter --pf`).
pub const POST_FILTER_BETA: f32 = 0.02;

pub struct DfnDenoiser {
    m: DfTract,
    inp: Array2<f32>,
    out: Array2<f32>,
    latency: usize,
    variant: DfnVariant,
}

// SAFETY: `DfTract` is !Send only because it holds `Rc`-backed tract values and boxed op states.
// Every `Rc` clone it creates lives inside the struct (or is dropped before `process` returns), so
// moving the whole denoiser to another thread transfers all owners together; it is never shared.
unsafe impl Send for DfnDenoiser {}

impl DfnDenoiser {
    pub fn new(variant: DfnVariant) -> anyhow::Result<Self> {
        let name = match variant {
            DfnVariant::LowLatency => models::DFN3_LL,
            DfnVariant::Standard => models::DFN3,
        };
        let bytes = models::load(name)?;
        let params = DfParams::from_bytes(&bytes).context("parse DeepFilterNet archive")?;
        // Post-filter (beta 0.02, the reference implementation's value) cleans up the residual
        // noise the mask leaves in each band; the attenuation limit is set by the caller.
        let rp = RuntimeParams::default_with_ch(1)
            .with_atten_lim(100.0)
            .with_post_filter(POST_FILTER_BETA);
        let m = DfTract::new(params, &rp).context("build DeepFilterNet graph")?;
        anyhow::ensure!(
            m.sr == 48_000 && m.hop_size == HOP,
            "unexpected model geometry"
        );
        // STFT overlap-add delay (fft_size - hop) plus the model's look-ahead frames.
        let latency = (m.fft_size - m.hop_size) + m.lookahead * m.hop_size;
        Ok(Self {
            m,
            inp: Array2::zeros((1, HOP)),
            out: Array2::zeros((1, HOP)),
            latency,
            variant,
        })
    }
    pub fn variant(&self) -> DfnVariant {
        self.variant
    }
}

impl Denoiser for DfnDenoiser {
    fn name(&self) -> &'static str {
        match self.variant {
            DfnVariant::LowLatency => "dfn3-ll",
            DfnVariant::Standard => "dfn3",
        }
    }
    fn process(&mut self, hop: &mut [f32]) {
        debug_assert_eq!(hop.len(), HOP);
        for (d, s) in self.inp.iter_mut().zip(hop.iter()) {
            *d = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        match self.m.process(self.inp.view(), self.out.view_mut()) {
            Ok(_) => {
                for (d, s) in hop.iter_mut().zip(self.out.iter()) {
                    *d = if s.is_finite() { *s } else { 0.0 };
                }
            }
            Err(_) => hop.fill(0.0),
        }
    }
    fn latency(&self) -> usize {
        self.latency
    }
    fn set_attenuation_limit_db(&mut self, db: f32) {
        self.m.set_atten_lim(db.clamp(10.0, 100.0));
    }
    fn realtime_safe(&self) -> bool {
        // tract allocates intermediate tensors on every run.
        false
    }
    fn reset(&mut self) {
        let _ = self.m.init();
    }
}
