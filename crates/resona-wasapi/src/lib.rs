//! Windows audio backend for Resona: WASAPI shared-mode, event-driven capture from the physical
//! mic and render into VB-CABLE, with the device-independent [`resona_engine::StreamAdapter`] in
//! between (format conversion, 48 kHz blocks, PI-controlled drift correction).
//!
//! The platform-independent parts (sample formats, app names, idle tracking) are unit-tested on
//! every OS; the WASAPI code itself is compiled and smoke-tested on Windows CI runners.

pub mod apps;
pub mod format;
pub mod idle;

#[cfg(windows)]
pub mod win;

use serde::Serialize;

/// An audio endpoint as shown in the device pickers.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Endpoint {
    /// Stable endpoint ID (what we persist to remember the user's choice).
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// Best-effort: a headphones/headset form factor (for the Speaker-mode suggestion).
    pub is_headphones: bool,
}

/// One app reading the virtual mic.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct LiveSession {
    pub pid: u32,
    pub app: String,
    pub active: bool,
}

/// What the backend should open.
#[derive(Clone, Debug, Default)]
pub struct WasapiConfig {
    /// Capture endpoint ID; `None` = the default communications capture device.
    pub capture_id: Option<String>,
    /// Render endpoint ID; `None` = VB-CABLE's "CABLE Input".
    pub render_id: Option<String>,
    /// Output ring target fill (ms); default 10.
    pub target_fill_ms: Option<f32>,
}
