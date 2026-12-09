//! Diagnostics export: settings, versions, device names, timings. Never audio (docs/PRIVACY.md).

use serde::Serialize;

#[derive(Serialize)]
pub struct Diagnostics<'a> {
    pub app_version: &'a str,
    pub os: &'static str,
    pub arch: &'static str,
    pub cpu_threads: usize,
    pub settings: &'a crate::settings::Settings,
    pub params: &'a resona_engine::EngineParams,
    pub status: &'a crate::host::HostStatus,
    pub latency: &'a resona_engine::LatencyReport,
    pub capture_devices: Vec<String>,
    pub render_devices: Vec<String>,
}

impl Diagnostics<'_> {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"))
    }
}
