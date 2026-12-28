//! Resona engine: the processing graph (§3), the voice gate (§4), presets, metering, the
//! device-independent stream adapter, and a virtual audio backend for tests and CI.

pub mod adapter;
pub mod backend;
pub mod chain;
pub mod delay;
pub mod engine;
pub mod meters;
pub mod ml;
pub mod offline;
pub mod params;
pub mod testsig;
pub mod voicecheck;
pub mod voiceid;

pub use adapter::{BlockProcessor, StreamAdapter, StreamFormat};
pub use backend::{AudioBackend, RunStats, SimConfig, SimEvent, VirtualBackend};
pub use engine::{create, CalibrationPhase, Controller, Engine, EngineStatus, LatencyReport};
pub use meters::MeterFrame;
pub use ml::MlMode;
pub use params::{builtin_presets, EngineParams, Preset, SimpleControls};
pub use resona_ai::DenoiserKind;
pub use resona_dsp::gate::{GateParams, GateState};
