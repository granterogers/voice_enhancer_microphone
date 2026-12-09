//! Accelerator validation (same rules as the UI's `isValidHotkey`).

pub fn is_valid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    if parts.len() < 2 {
        return false;
    }
    let (key, mods) = parts.split_last().unwrap();
    let allowed = ["Ctrl", "Alt", "Shift", "Super", "CmdOrCtrl"];
    let mut seen = Vec::new();
    for m in mods {
        if !allowed.contains(m) || seen.contains(m) {
            return false;
        }
        seen.push(*m);
    }
    let k = *key;
    (k.len() == 1
        && k.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        || matches!(k, "Space" | "Pause" | "ScrollLock")
        || (k.starts_with('F')
            && k[1..]
                .parse::<u8>()
                .map(|n| (1..=24).contains(&n))
                .unwrap_or(false))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hotkeys() {
        for ok in ["Ctrl+Alt+M", "Ctrl+Shift+F12", "Alt+Space", "Super+Shift+1"] {
            assert!(super::is_valid(ok), "{ok}");
        }
        for bad in [
            "M",
            "Ctrl+Ctrl+M",
            "Ctrl+Alt+m",
            "Ctrl+F25",
            "Hyper+M",
            "",
            "Ctrl+Alt+",
        ] {
            assert!(!super::is_valid(bad), "{bad}");
        }
    }
}
