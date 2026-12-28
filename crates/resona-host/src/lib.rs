//! Resona's app host, shared by the desktop app (Tauri) and tests: the audio session lifecycle
//! ([`host::AudioHost`]), settings, presets, Wi-Fi rules, UI metering and diagnostics. It has no UI
//! dependency, so all of it is tested on every OS.

pub mod cable;
pub mod callsim;
pub mod demo;
pub mod diagnostics;
pub mod host;
pub mod hotkey;
pub mod meters;
pub mod picker;
pub mod presets;
pub mod selftest;
pub mod settings;
pub mod ssid;
pub mod tap;
pub mod voiceprints;

pub use callsim::ListenAs;
pub use host::{AudioHost, BackendChoice, HostStatus, RecordingState};
pub use meters::UiMeters;
pub use presets::PresetStore;
pub use resona_wasapi::{Endpoint, LiveSession};
pub use settings::{Settings, SsidRule};

/// Defaults the UI's browser mock uses (`app/src/lib/defaults.json`), generated from the engine so
/// the two can't drift (checked by a test).
pub fn ui_defaults_json(version: &str) -> String {
    let v = serde_json::json!({
        "version": version,
        "params": resona_engine::EngineParams::default(),
        "presets": resona_engine::builtin_presets(),
    });
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

#[cfg(test)]
mod tests {
    #[test]
    fn ui_defaults_are_current() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../app/src/lib/defaults.json"
        );
        let want = super::ui_defaults_json(env!("CARGO_PKG_VERSION"));
        if std::env::var_os("RESONA_UPDATE_DEFAULTS").is_some() {
            std::fs::write(path, &want).unwrap();
        }
        // Windows checkouts may convert to CRLF; compare content, not line endings.
        let got = std::fs::read_to_string(path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            got == want,
            "app/src/lib/defaults.json is stale: run `RESONA_UPDATE_DEFAULTS=1 cargo test -p resona-host`"
        );
    }
}
