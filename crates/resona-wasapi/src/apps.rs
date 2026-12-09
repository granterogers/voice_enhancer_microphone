//! Friendly names for the apps reading the virtual mic ("Live in: Teams / Zoom / Chrome").

/// Map a process image path (or file name) to a friendly app name.
pub fn friendly_app_name(image: &str) -> String {
    let file = image.rsplit(['\\', '/']).next().unwrap_or(image);
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file);
    let lower = stem.to_ascii_lowercase();
    let known: &[(&str, &str)] = &[
        ("ms-teams", "Teams"),
        ("teams", "Teams"),
        ("msteams", "Teams"),
        ("zoom", "Zoom"),
        ("cpthost", "Zoom"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("msedgewebview2", "Edge"),
        ("firefox", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("arc", "Arc"),
        ("slack", "Slack"),
        ("discord", "Discord"),
        ("webexhost", "Webex"),
        ("ciscocollabhost", "Webex"),
        ("atmgr", "Webex"),
        ("skype", "Skype"),
        ("obs64", "OBS"),
        ("obs32", "OBS"),
        ("audacity", "Audacity"),
        ("gotomeeting", "GoTo"),
        ("g2mcomm", "GoTo"),
        ("ringcentral", "RingCentral"),
        ("whatsapp", "WhatsApp"),
        ("telegram", "Telegram"),
        ("signal", "Signal"),
        ("audiodg", "Windows"),
        ("soundrecorder", "Sound Recorder"),
    ];
    for (k, v) in known {
        if lower == *k {
            return (*v).to_string();
        }
    }
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "Unknown".into(),
    }
}

/// Is this render endpoint VB-CABLE's input ("CABLE Input (VB-Audio Virtual Cable)")?
pub fn is_vb_cable_render(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("cable input") && (n.contains("vb-audio") || n.starts_with("cable input"))
}

/// Is this capture endpoint VB-CABLE's output (what Teams/Zoom record from)?
pub fn is_vb_cable_capture(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("cable output") && (n.contains("vb-audio") || n.starts_with("cable output"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(
            friendly_app_name(r"C:\Program Files\WindowsApps\MSTeams\ms-teams.exe"),
            "Teams"
        );
        assert_eq!(friendly_app_name("Zoom.exe"), "Zoom");
        assert_eq!(friendly_app_name("chrome.exe"), "Chrome");
        assert_eq!(friendly_app_name("myrecorder.exe"), "Myrecorder");
        assert!(is_vb_cable_render("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(!is_vb_cable_render("Speakers (Realtek(R) Audio)"));
        assert!(is_vb_cable_capture("CABLE Output (VB-Audio Virtual Cable)"));
    }
}
