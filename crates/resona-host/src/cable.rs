//! VB-CABLE tidy-up, on every OS: on Windows it renames VB-CABLE's microphone to "Resona
//! Microphone" and turns its extra 16-channel playback device off (see
//! `resona_wasapi::win::cable`); elsewhere VB-CABLE never exists.

use serde::Serialize;

pub use resona_wasapi::apps::{CABLE_LINK_NAME, CABLE_MIC_NAME};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CableState {
    pub installed: bool,
    pub tidy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Windows wants admin rights for the change.
    NeedsAdmin,
    NotInstalled,
}

/// Exit codes of `Resona.exe --cable …` and `resona-cli cable …`.
pub mod exit {
    pub const DONE: i32 = 0;
    pub const FAILED: i32 = 1;
    pub const NOT_INSTALLED: i32 = 3;
    pub const NEEDS_ADMIN: i32 = 4;
}

impl Outcome {
    pub fn exit_code(self) -> i32 {
        match self {
            Outcome::Done => exit::DONE,
            Outcome::NeedsAdmin => exit::NEEDS_ADMIN,
            Outcome::NotInstalled => exit::NOT_INSTALLED,
        }
    }

    pub fn from_exit_code(code: i32) -> Option<Self> {
        match code {
            exit::DONE => Some(Outcome::Done),
            exit::NEEDS_ADMIN => Some(Outcome::NeedsAdmin),
            exit::NOT_INSTALLED => Some(Outcome::NotInstalled),
            _ => None,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use resona_wasapi::win;

    fn map(o: win::TidyOutcome) -> Outcome {
        match o {
            win::TidyOutcome::Done => Outcome::Done,
            win::TidyOutcome::NeedsAdmin => Outcome::NeedsAdmin,
            win::TidyOutcome::NotInstalled => Outcome::NotInstalled,
        }
    }

    pub fn state() -> CableState {
        match win::cable_state() {
            Ok(s) => CableState {
                installed: s.installed,
                tidy: s.tidy,
            },
            Err(e) => {
                log::warn!("couldn't read VB-CABLE's devices: {e:#}");
                CableState::default()
            }
        }
    }

    pub fn report() -> Vec<String> {
        win::cable_report().unwrap_or_else(|e| vec![format!("error: {e:#}")])
    }

    pub fn set_tidy(on: bool) -> anyhow::Result<Outcome> {
        Ok(map(if on {
            win::tidy_vb_cable()?
        } else {
            win::restore_vb_cable()?
        }))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn state() -> CableState {
        CableState::default()
    }

    pub fn report() -> Vec<String> {
        Vec::new()
    }

    pub fn set_tidy(_on: bool) -> anyhow::Result<Outcome> {
        Ok(Outcome::NotInstalled)
    }
}

/// Is VB-CABLE installed, and named for Resona?
pub fn state() -> CableState {
    imp::state()
}

/// VB-CABLE's endpoints as apps see them (`microphone|playback`, name, full name, `on|off`,
/// tab-separated), for `--cable status`.
pub fn report() -> Vec<String> {
    imp::report()
}

/// `true`: rename for Resona and turn the 16-channel device off. `false`: VB-CABLE's own names
/// and devices again.
pub fn set_tidy(on: bool) -> anyhow::Result<Outcome> {
    imp::set_tidy(on)
}

/// The name call apps show for Resona's microphone.
pub fn call_mic_name(s: CableState) -> &'static str {
    if s.tidy {
        CABLE_MIC_NAME
    } else {
        "CABLE Output"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_round_trip() {
        for o in [Outcome::Done, Outcome::NeedsAdmin, Outcome::NotInstalled] {
            assert_eq!(Outcome::from_exit_code(o.exit_code()), Some(o));
        }
        assert_eq!(Outcome::from_exit_code(exit::FAILED), None);
    }

    #[test]
    fn nothing_to_tidy_off_windows() {
        if cfg!(not(windows)) {
            assert_eq!(state(), CableState::default());
            assert_eq!(set_tidy(true).unwrap(), Outcome::NotInstalled);
        }
        assert_eq!(call_mic_name(CableState::default()), "CABLE Output");
    }
}
