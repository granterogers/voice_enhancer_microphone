//! One-click VB-CABLE install. Resona never ships VB-CABLE: on the user's click it downloads
//! VB-Audio's own driver pack from vb-audio.com, checks it against the SHA-256 pinned below,
//! unpacks it to a temporary folder and opens VB-Audio's setup — which asks Windows for admin
//! rights and shows its own licence and "Install Driver" button. The pack's licence forbids
//! folding it into another installer without the author's agreement, so the user always runs
//! VB-Audio's setup themselves. VB-CABLE is donationware by VB-Audio Software (www.vb-cable.com).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// VB-Audio's public download link for the current pack (from https://vb-audio.com/Cable/).
pub const PACK_URL: &str = "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip";
/// SHA-256 of that pack (Nov 2026, 1 324 680 bytes). A new pack gets a new file name; until this
/// is updated the old one keeps working, and any mismatch falls back to the download page.
pub const PACK_SHA256: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";
const MAX_SIZE: u64 = 8 << 20;
/// The 64-bit setup (Resona is x64-only; it also installs the ARM64 driver on Windows on Arm).
pub const SETUP: &str = "VBCABLE_Setup_x64.exe";

/// Download the pack and check it.
pub fn download() -> anyhow::Result<Vec<u8>> {
    let resp = crate::update::agent(Duration::from_secs(120))?
        .get(PACK_URL)
        .set("User-Agent", "Resona-vbcable-install")
        .call()?;
    let mut bytes = Vec::with_capacity(2 << 20);
    resp.into_reader()
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)?;
    verify(&bytes)?;
    Ok(bytes)
}

pub fn verify(bytes: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(bytes.len() as u64 <= MAX_SIZE, "the download is too large");
    let got = crate::update::hex(&Sha256::digest(bytes));
    anyhow::ensure!(
        got == PACK_SHA256,
        "the download from vb-audio.com isn't the expected VB-CABLE pack (sha256 {got})"
    );
    Ok(())
}

/// Unpack every file into `dir`, emptied first (the pack is flat: setup, .inf, .sys, .cat).
/// Entries with a path are refused rather than trusted.
pub fn unpack(bytes: &[u8], dir: &Path) -> anyhow::Result<PathBuf> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().to_string();
        anyhow::ensure!(
            !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != "..",
            "unexpected entry {name:?} in the VB-CABLE pack"
        );
        let mut out = std::fs::File::create(dir.join(&name))?;
        std::io::copy(&mut f, &mut out)?;
    }
    let setup = dir.join(SETUP);
    anyhow::ensure!(setup.is_file(), "{SETUP} is missing from the VB-CABLE pack");
    Ok(setup)
}

/// Where the pack is unpacked; removed again after the setup closes.
pub fn work_dir() -> PathBuf {
    std::env::temp_dir().join("Resona-VBCABLE")
}

#[cfg_attr(not(windows), allow(dead_code))]
pub enum SetupResult {
    /// VB-Audio's setup ran and closed (installed, or the user closed it).
    Closed,
    /// The user said no to Windows' admin prompt.
    Declined,
}

/// Open VB-Audio's setup and wait for it to close. Its manifest requires admin rights, so
/// Windows shows the UAC prompt.
#[cfg(windows)]
pub fn run_setup(setup: &Path) -> anyhow::Result<SetupResult> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |p: &std::ffi::OsStr| p.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let file = wide(setup.as_os_str());
    let dir = wide(setup.parent().unwrap_or(Path::new(".")).as_os_str());
    let verb = wide(std::ffi::OsStr::new("open"));
    // SAFETY: a zeroed SHELLEXECUTEINFOW is valid; every pointer we set outlives the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpDirectory = dir.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    // SAFETY: `info` is fully initialised above.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: plain thread-local error read.
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            return Ok(SetupResult::Declined);
        }
        anyhow::bail!("couldn't start VB-CABLE's setup (Windows error {err})");
    }
    if !info.hProcess.is_null() {
        // SAFETY: we own the process handle returned by ShellExecuteExW.
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            CloseHandle(info.hProcess);
        }
    }
    Ok(SetupResult::Closed)
}

#[cfg(not(windows))]
pub fn run_setup(_setup: &Path) -> anyhow::Result<SetupResult> {
    anyhow::bail!("VB-CABLE installs on Windows only")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in entries {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn only_the_pinned_pack_passes() {
        assert!(verify(b"not the pack").is_err());
        assert!(verify(&vec![0u8; (MAX_SIZE + 1) as usize]).is_err());
    }

    #[test]
    fn unpacks_a_flat_pack_and_finds_the_setup() {
        let dir = std::env::temp_dir().join(format!("resona-vbc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let z = zip_of(&[(SETUP, b"exe"), ("vbMmeCable64_win10.inf", b"inf")]);
        let setup = unpack(&z, &dir).unwrap();
        assert_eq!(std::fs::read(&setup).unwrap(), b"exe");
        assert!(dir.join("vbMmeCable64_win10.inf").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_paths_and_a_pack_without_setup() {
        let dir = std::env::temp_dir().join(format!("resona-vbc2-{}", std::process::id()));
        for bad in ["../evil.exe", "sub/x.sys", "C:x", "a\\b"] {
            let z = zip_of(&[(SETUP, b"exe"), (bad, b"x")]);
            assert!(unpack(&z, &dir).is_err(), "{bad} accepted");
        }
        assert!(unpack(&zip_of(&[("readme.txt", b"hi")]), &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real pack from vb-audio.com matches the pin and holds the setup (needs network).
    #[test]
    #[ignore]
    fn real_pack_matches_the_pin() {
        let bytes = download().unwrap();
        let dir = std::env::temp_dir().join("resona-vbc-real");
        assert!(unpack(&bytes, &dir).unwrap().is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
