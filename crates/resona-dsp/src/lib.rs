//! Resona DSP: small, allocation-free (after construction), unit-tested audio building blocks.
//!
//! Every processor works on `f32` mono buffers in place. Construction may allocate; `process`
//! never does. All parameter setters are smoothed so changes never click.

pub mod biquad;
pub mod compressor;
pub mod dc;
pub mod deesser;
pub mod dehiss;
pub mod expander;
pub mod gate;
pub mod leveler;
pub mod limiter;
pub mod meter;
pub mod noise_floor;
pub mod resample;
pub mod saturator;
pub mod smooth;
pub mod util;

pub use util::{db_to_lin, lin_to_db};

/// Engine sample rate. Everything inside the chain runs at 48 kHz.
pub const SAMPLE_RATE: f32 = 48_000.0;
/// Engine block size: 10 ms at 48 kHz.
pub const BLOCK: usize = 480;
