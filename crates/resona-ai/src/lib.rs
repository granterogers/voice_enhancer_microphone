//! Model wrappers behind small traits so the engine (and its tests) never depend on a specific
//! network.
//!
//! * [`DfnDenoiser`]: DeepFilterNet3 (low-latency "LL" or standard) via the vendored libDF tract
//!   backend.
//! * [`RnnoiseDenoiser`]: RNNoise via the pure-Rust `nnnoiseless` port (battery saver).
//! * [`SileroVad`]: Silero VAD v6.2 (16 kHz, frozen graph) via tract.

pub mod bench;
pub mod dfn;
pub mod models;
pub mod rnnoise;
pub mod silero;
pub mod speaker;

pub use dfn::{DfnDenoiser, DfnVariant};
pub use rnnoise::RnnoiseDenoiser;
pub use silero::SileroVad;
pub use speaker::SpeakerEmbedder;

use serde::{Deserialize, Serialize};

/// Hop size of every denoiser: 10 ms at 48 kHz.
pub const HOP: usize = 480;

/// A streaming 48 kHz mono denoiser processing one 480-sample hop at a time.
pub trait Denoiser: Send {
    fn name(&self) -> &'static str;
    /// Denoise one hop in place. Must not panic on any finite input.
    fn process(&mut self, hop: &mut [f32]);
    /// Algorithmic latency in samples (input→output alignment).
    fn latency(&self) -> usize;
    /// Maximum attenuation applied to noise, in dB (10..100).
    fn set_attenuation_limit_db(&mut self, db: f32);
    /// True if `process` never allocates or blocks (safe for the real-time thread).
    fn realtime_safe(&self) -> bool;
    fn reset(&mut self);
}

/// A streaming voice-activity detector fed with 16 kHz audio.
pub trait Vad: Send {
    /// Push 16 kHz samples; returns the newest speech probability if a window completed.
    fn push(&mut self, samples_16k: &[f32]) -> Option<f32>;
    fn reset(&mut self);
}

/// Which denoiser a preset uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DenoiserKind {
    /// DeepFilterNet3 low-latency (default).
    #[default]
    Dfn3Ll,
    /// DeepFilterNet3 standard ("Studio", +20 ms look-ahead).
    Dfn3,
    /// RNNoise ("Battery saver").
    Rnnoise,
    /// No denoising.
    Off,
}

impl DenoiserKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dfn3Ll => "DeepFilterNet3 LL",
            Self::Dfn3 => "DeepFilterNet3 Studio",
            Self::Rnnoise => "RNNoise",
            Self::Off => "Off",
        }
    }
}

/// Pass-through denoiser (used for "Off" and in tests).
#[derive(Default)]
pub struct NullDenoiser;

impl Denoiser for NullDenoiser {
    fn name(&self) -> &'static str {
        "off"
    }
    fn process(&mut self, _hop: &mut [f32]) {}
    fn latency(&self) -> usize {
        0
    }
    fn set_attenuation_limit_db(&mut self, _db: f32) {}
    fn realtime_safe(&self) -> bool {
        true
    }
    fn reset(&mut self) {}
}

/// Build a denoiser of the given kind.
pub fn make_denoiser(kind: DenoiserKind, atten_db: f32) -> anyhow::Result<Box<dyn Denoiser>> {
    let mut d: Box<dyn Denoiser> = match kind {
        DenoiserKind::Dfn3Ll => Box::new(DfnDenoiser::new(DfnVariant::LowLatency)?),
        DenoiserKind::Dfn3 => Box::new(DfnDenoiser::new(DfnVariant::Standard)?),
        DenoiserKind::Rnnoise => Box::new(RnnoiseDenoiser::new()),
        DenoiserKind::Off => Box::new(NullDenoiser),
    };
    d.set_attenuation_limit_db(atten_db);
    Ok(d)
}
