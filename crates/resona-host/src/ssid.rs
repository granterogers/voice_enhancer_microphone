//! Wi-Fi network (SSID) → preset rules. The SSID comes from `netsh wlan show interfaces`
//! (no location permission or extra API needed; runs on the host's 5 s timer, never the audio
//! thread).

use crate::settings::SsidRule;

/// Extract the connected SSID from `netsh wlan show interfaces` output (English and localised
/// output both use the literal `SSID` key; `BSSID` lines are skipped).
pub fn parse_netsh(out: &str) -> Option<String> {
    let mut connected = None;
    let mut ssid = None;
    for line in out.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k == "SSID" && !v.is_empty() && ssid.is_none() {
            ssid = Some(v.to_string());
        } else if k == "State" {
            connected = Some(v.eq_ignore_ascii_case("connected"));
        }
    }
    match connected {
        Some(false) => None,
        _ => ssid,
    }
}

/// Current SSID (Windows only; `None` elsewhere or when not on Wi-Fi).
pub fn current_ssid() -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("netsh")
            .args(["wlan", "show", "interfaces"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        parse_netsh(&String::from_utf8_lossy(&out.stdout))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn rule_for<'a>(rules: &'a [SsidRule], ssid: &str) -> Option<&'a SsidRule> {
    rules.iter().find(|r| r.ssid == ssid)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
There is 1 interface on the system:

    Name                   : Wi-Fi
    Description            : Intel(R) Wi-Fi 6 AX201 160MHz
    GUID                   : 0c1d2e3f-0000-0000-0000-000000000000
    Physical address       : aa:bb:cc:dd:ee:ff
    State                  : connected
    SSID                   : Café: Guest
    BSSID                  : 11:22:33:44:55:66
    Network type           : Infrastructure
";

    #[test]
    fn parses_connected_ssid_with_colon() {
        assert_eq!(parse_netsh(SAMPLE).as_deref(), Some("Café: Guest"));
    }

    #[test]
    fn disconnected_is_none() {
        let s = SAMPLE.replace(
            "State                  : connected",
            "State                  : disconnected",
        );
        assert_eq!(parse_netsh(&s), None);
        assert_eq!(
            parse_netsh("There is no wireless interface on the system."),
            None
        );
    }

    #[test]
    fn rule_lookup() {
        let rules = vec![SsidRule {
            ssid: "Home".into(),
            preset_id: "quiet-room".into(),
        }];
        assert_eq!(rule_for(&rules, "Home").unwrap().preset_id, "quiet-room");
        assert!(rule_for(&rules, "home").is_none());
    }
}
