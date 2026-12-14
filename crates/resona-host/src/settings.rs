//! User settings, persisted as JSON in the app's data directory.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SsidRule {
    pub ssid: String,
    pub preset_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub onboarded: bool,
    pub advanced: bool,
    /// Remembered microphone (endpoint ID); `None` = Windows default communications device.
    pub capture_id: Option<String>,
    pub active_preset: String,
    pub hotkey_mute: String,
    pub hotkey_bypass: String,
    pub autostart: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub ssid_rules: Vec<SsidRule>,
    /// Check GitHub every few hours and install newer releases in the background — the only
    /// network calls Resona makes (see docs/PRIVACY.md). On by default; off means no network use.
    pub auto_update: bool,
    pub suggest_speaker_mode: bool,
    /// "Hear yourself": how the monitor and playback sound, and the monitor's extra delay.
    pub listen_as: crate::callsim::ListenAs,
    pub monitor_delay_ms: u32,
    /// Keep VB-CABLE named for Resona ("Resona Microphone") with its extra 16-channel device off.
    pub tidy_cable: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            onboarded: false,
            advanced: false,
            capture_id: None,
            active_preset: resona_engine::params::default_preset_id().into(),
            hotkey_mute: "Ctrl+Alt+M".into(),
            hotkey_bypass: "Ctrl+Alt+B".into(),
            autostart: true,
            start_minimized: false,
            close_to_tray: true,
            ssid_rules: Vec::new(),
            auto_update: true,
            suggest_speaker_mode: true,
            listen_as: crate::callsim::ListenAs::Direct,
            monitor_delay_ms: 0,
            tidy_cable: true,
        }
    }
}

impl Settings {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    /// Load settings; a missing or corrupt file yields the defaults (a corrupt file is kept as
    /// `settings.json.bad` for diagnosis).
    pub fn load(dir: &Path) -> Self {
        let p = Self::path(dir);
        match std::fs::read_to_string(&p) {
            Ok(s) => match serde_json::from_str::<Settings>(&s) {
                Ok(v) => v.sanitized(),
                Err(e) => {
                    log::warn!("settings.json is invalid ({e}); using defaults");
                    let _ = std::fs::rename(&p, p.with_extension("json.bad"));
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        write_atomic(
            &Self::path(dir),
            serde_json::to_string_pretty(self)?.as_bytes(),
        )
    }

    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        if !crate::hotkey::is_valid(&self.hotkey_mute) {
            self.hotkey_mute = d.hotkey_mute;
        }
        if !crate::hotkey::is_valid(&self.hotkey_bypass) || self.hotkey_bypass == self.hotkey_mute {
            self.hotkey_bypass = d.hotkey_bypass;
        }
        self.ssid_rules
            .retain(|r| !r.ssid.is_empty() && r.ssid.len() <= 64);
        self.ssid_rules.truncate(32);
        self.monitor_delay_ms = self.monitor_delay_ms.min(crate::host::MAX_MONITOR_DELAY_MS);
        self
    }
}

/// Write via a temp file + rename so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        let mut s = Settings {
            onboarded: true,
            ..Default::default()
        };
        s.ssid_rules.push(SsidRule {
            ssid: "Café Wi-Fi".into(),
            preset_id: "cafe".into(),
        });
        s.listen_as = crate::callsim::ListenAs::WeakCall;
        s.monitor_delay_ms = 1_500;
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        let json = std::fs::read_to_string(Settings::path(dir.path())).unwrap();
        assert!(json.contains("\"listen_as\": \"weak_call\""), "{json}");
        let long = Settings {
            monitor_delay_ms: 60_000,
            ..Default::default()
        };
        assert_eq!(long.sanitized().monitor_delay_ms, 5_000);
    }

    #[test]
    fn corrupt_file_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(Settings::path(dir.path()), "{ not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        assert!(dir.path().join("settings.json.bad").exists());
    }

    #[test]
    fn partial_file_keeps_known_fields() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            Settings::path(dir.path()),
            r#"{"onboarded":true,"hotkey_mute":"Nope","future_field":1}"#,
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert!(s.onboarded);
        assert_eq!(s.hotkey_mute, "Ctrl+Alt+M");
    }
}
