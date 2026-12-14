//! Background self-update for the single-file `Resona.exe` (docs/PRIVACY.md, docs/DECISIONS.md).
//!
//! Every few hours: ask GitHub for the latest release; if it's newer, download its `Resona.exe`
//! into the app's local data folder, check its size and the SHA-256 published in the release
//! notes, run the download's own `--self-test` (it must start, load its models and report the
//! expected version), then swap it in place of the running exe. The running copy keeps working;
//! the new version starts at the next launch, or straight away at a quiet moment (see `lib.rs`).
//!
//! A copy installed with `Resona-Setup.exe` updates the same way, and the version shown in
//! Settings → Apps is brought up to date.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API: &str =
    "https://api.github.com/repos/granterogers/voice_enhancer_microphone/releases/latest";
/// Downloads are only taken from this repository's release assets.
const DOWNLOAD_PREFIX: &str =
    "https://github.com/granterogers/voice_enhancer_microphone/releases/download/";
const ASSET: &str = "Resona.exe";
/// Sanity bounds for the exe (the 0.1.x builds are ~74 MB).
const MIN_SIZE: u64 = 5 << 20;
const MAX_SIZE: u64 = 400 << 20;

/// What the UI is told: a newer version exists (`ready: false`, the user can download it) or it
/// has been installed and takes effect at the next start (`ready: true`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: Option<String>,
    pub size: u64,
    pub sha256: Option<String>,
}

/// The parts of a GitHub "latest release" response the updater needs.
pub fn parse_release(v: &serde_json::Value) -> Option<Release> {
    let version = v
        .get("tag_name")?
        .as_str()?
        .trim_start_matches('v')
        .to_string();
    let asset = v.get("assets").and_then(|a| a.as_array()).and_then(|a| {
        a.iter()
            .find(|x| x.get("name").and_then(|n| n.as_str()) == Some(ASSET))
    });
    let url = asset
        .and_then(|a| a.get("browser_download_url")?.as_str())
        .filter(|u| u.starts_with(DOWNLOAD_PREFIX))
        .map(String::from);
    let size = asset.and_then(|a| a.get("size")?.as_u64()).unwrap_or(0);
    let sha256 = v
        .get("body")
        .and_then(|b| b.as_str())
        .and_then(sha256_from_notes);
    Some(Release {
        version,
        url,
        size,
        sha256,
    })
}

/// The exe's SHA-256 from release notes written by `scripts/release-notes.sh`:
/// "SHA-256 of `Resona.exe`: `<64 hex>`".
pub fn sha256_from_notes(body: &str) -> Option<String> {
    let line = body
        .lines()
        .find(|l| l.contains("SHA-256 of `Resona.exe`"))?;
    line.split('`')
        .map(str::trim)
        .find(|t| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|t| t.to_ascii_lowercase())
}

/// `a` is a newer release than `b` (numeric major.minor.patch; pre-release suffixes ignored).
pub fn version_newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split(['.', '-'])
            .take(3)
            .map(|x| x.parse().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

pub(crate) fn agent(timeout: Duration) -> anyhow::Result<ureq::Agent> {
    let tls = native_tls::TlsConnector::new()?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(15))
        .timeout(timeout)
        .build())
}

/// The latest published release, or `None` when it isn't newer than this build. Nothing is sent
/// but a generic User-Agent.
pub fn check() -> anyhow::Result<Option<Release>> {
    let v: serde_json::Value = agent(Duration::from_secs(20))?
        .get(RELEASES_API)
        .set("User-Agent", "Resona-update-check")
        .set("Accept", "application/vnd.github+json")
        .call()?
        .into_json()?;
    let r = parse_release(&v).ok_or_else(|| anyhow::anyhow!("unexpected release JSON"))?;
    Ok(version_newer(&r.version, VERSION).then_some(r))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Download the release's exe to `dest` and check its size and SHA-256.
pub fn download(r: &Release, dest: &Path) -> anyhow::Result<()> {
    let url = r
        .url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("no {ASSET} in the release"))?;
    let want = r
        .sha256
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("release notes carry no SHA-256"))?;
    anyhow::ensure!(
        (MIN_SIZE..=MAX_SIZE).contains(&r.size),
        "unexpected size {}",
        r.size
    );
    let resp = agent(Duration::from_secs(600))?
        .get(url)
        .set("User-Agent", "Resona-update-check")
        .call()?;
    let part = dest.with_extension("part");
    let mut f = std::fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut reader = resp.into_reader().take(MAX_SIZE + 1);
    let mut buf = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        f.write_all(&buf[..n])?;
        total += n as u64;
    }
    f.sync_all()?;
    drop(f);
    let got = hex(&hasher.finalize());
    if total != r.size || got != want {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("download check failed: {total} bytes, sha256 {got}");
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// Run the downloaded exe's `--self-test`: it must pass and report the expected version.
pub fn verify_runs(exe: &Path, version: &str) -> anyhow::Result<()> {
    let out = std::env::temp_dir().join("resona-update-check.txt");
    let mut child = Command::new(exe)
        .args(["--self-test", "--seconds", "1"])
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&out)?)
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            anyhow::bail!("self-test timed out");
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let text = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    anyhow::ensure!(status.success(), "self-test failed: {text}");
    anyhow::ensure!(
        text.lines().next() == Some(&format!("Resona {version} self-test")),
        "self-test reported another version: {text}"
    );
    Ok(())
}

/// Download, check and install `r` in place of the running exe. Returns once the new exe is in
/// place; the running process carries on unchanged.
pub fn install(r: &Release, staging_dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(staging_dir)?;
    let staged = staging_dir.join(format!("Resona-{}.exe", r.version));
    let result = (|| {
        download(r, &staged)?;
        verify_runs(&staged, &r.version)?;
        let dir = exe_dir();
        self_replace::self_replace(&staged)?;
        record_installed_version(dir.as_deref(), &r.version);
        Ok(())
    })();
    let _ = std::fs::remove_file(&staged);
    result
}

/// `--apply-update <exe>` (CI smoke test): run the verify-and-replace steps of an update on a
/// local file, which must be this same version.
pub fn apply_local(staged: &Path) -> anyhow::Result<()> {
    verify_runs(staged, VERSION)?;
    let dir = exe_dir();
    self_replace::self_replace(staged)?;
    record_installed_version(dir.as_deref(), VERSION);
    Ok(())
}

/// The running exe's folder, read before the swap (afterwards the running image may have been
/// moved aside).
fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

/// The Settings → Apps entry `Resona-Setup.exe` writes (per-user install).
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona";

/// Whether the uninstall entry's `InstallLocation` (the installer writes it quoted) is `dir`.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows build reads the registry
pub fn same_install_dir(install_location: &str, dir: &Path) -> bool {
    fn norm(s: &str) -> String {
        s.trim()
            .trim_matches('"')
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    let loc = norm(install_location);
    !loc.is_empty() && loc == norm(&dir.to_string_lossy())
}

/// After an update, if this copy is the one `Resona-Setup.exe` installed, set the version shown in
/// Settings → Apps to `version`. A portable copy (no entry, or an entry for another folder) is left
/// alone. Failures are logged, never fatal: the update itself has already succeeded.
fn record_installed_version(dir: Option<&Path>, version: &str) {
    let Some(dir) = dir else { return };
    #[cfg(windows)]
    if let Some(loc) = registry::read_hkcu(UNINSTALL_KEY, "InstallLocation") {
        if same_install_dir(&loc, dir) {
            match registry::write_hkcu(UNINSTALL_KEY, "DisplayVersion", version) {
                Ok(()) => log::info!("Settings → Apps now shows Resona {version}"),
                Err(e) => log::warn!("couldn't update the version in Settings → Apps: {e}"),
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (dir, version, UNINSTALL_KEY);
}

#[cfg(windows)]
mod registry {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_hkcu(key: &str, value: &str) -> Option<String> {
        let (k, v) = (wide(key), wide(value));
        let mut buf = vec![0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: NUL-terminated key and value names; `buf` has room for `bytes` bytes.
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                k.as_ptr(),
                v.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let len = (bytes as usize / 2).min(buf.len());
        Some(
            String::from_utf16_lossy(&buf[..len])
                .trim_end_matches('\0')
                .to_string(),
        )
    }

    pub fn write_hkcu(key: &str, value: &str, data: &str) -> std::io::Result<()> {
        let (k, v, d) = (wide(key), wide(value), wide(data));
        // SAFETY: NUL-terminated strings; the size in bytes includes the terminating NUL.
        let rc = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                k.as_ptr(),
                v.as_ptr(),
                REG_SZ,
                d.as_ptr().cast(),
                (d.len() * 2) as u32,
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(rc as i32))
        }
    }
}

/// Where updates are staged: `%LOCALAPPDATA%\app.resona.desktop\update` (never beside the exe).
pub fn staging_dir(local_data: &Path) -> PathBuf {
    local_data.join("update")
}

/// Whether this build can replace itself: a release build of the Windows exe.
pub fn supported() -> bool {
    cfg!(windows) && !cfg!(debug_assertions)
}

/// Start the (new) exe at `exe` after this process exits, then return so the caller can exit.
/// The child waits for this process (`--after-update <pid>`) so single-instance doesn't hand
/// it back to us.
pub fn relaunch(exe: &Path, hidden: bool) -> std::io::Result<()> {
    let mut c = Command::new(exe);
    c.arg("--after-update").arg(std::process::id().to_string());
    if hidden {
        c.arg("--minimized");
    }
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// `--after-update <pid>`: wait (up to 20 s) for the process we replaced to exit.
pub fn wait_for_previous(args: &[String]) {
    let Some(pid) = args
        .iter()
        .position(|a| a == "--after-update")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse::<u32>().ok())
    else {
        return;
    };
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 20_000);
            CloseHandle(h);
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "6f1ed002ab5595859014ebf0951522d9b26b6b3dfb5d4ae0ac8f1f3c9e4c4a1b";

    #[test]
    fn versions_compare() {
        assert!(version_newer("0.2.0", "0.1.9"));
        assert!(version_newer("1.0.0", "0.9.9"));
        assert!(version_newer("0.1.10", "0.1.9"));
        assert!(!version_newer("0.1.0", "0.1.0"));
        assert!(!version_newer("0.1.0-beta", "0.1.0"));
        assert!(!version_newer("0.1.0", "0.1.1"));
    }

    #[test]
    fn notes_sha() {
        let notes = format!(
            "### Install\n\nSHA-256 of `Resona.exe`: `{}`\n(check in PowerShell)\n",
            SHA.to_uppercase()
        );
        assert_eq!(sha256_from_notes(&notes).as_deref(), Some(SHA));
        assert_eq!(sha256_from_notes("SHA-256 of `Resona.exe`: `abc`"), None);
        assert_eq!(sha256_from_notes("no checksum here"), None);
        // Since 0.1.3 the notes list the installer first; the exe's line must still win.
        let both = format!(
            "SHA-256 of `Resona-Setup.exe`: `{}`\n\nSHA-256 of `Resona.exe`: `{SHA}`\n",
            "b".repeat(64)
        );
        assert_eq!(sha256_from_notes(&both).as_deref(), Some(SHA));
    }

    #[test]
    fn release_json() {
        let v = serde_json::json!({
            "tag_name": "v0.2.0",
            "body": format!("notes\nSHA-256 of `Resona.exe`: `{SHA}`"),
            "assets": [
                { "name": "other.zip", "size": 1,
                  "browser_download_url": format!("{DOWNLOAD_PREFIX}v0.2.0/other.zip") },
                { "name": "Resona.exe", "size": 77_000_000,
                  "browser_download_url": format!("{DOWNLOAD_PREFIX}v0.2.0/Resona.exe") }
            ]
        });
        let r = parse_release(&v).unwrap();
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.size, 77_000_000);
        assert_eq!(r.sha256.as_deref(), Some(SHA));
        assert!(r.url.unwrap().ends_with("/v0.2.0/Resona.exe"));

        // An asset served from anywhere else is ignored.
        let v = serde_json::json!({
            "tag_name": "v0.2.0",
            "assets": [{ "name": "Resona.exe", "size": 77_000_000,
                         "browser_download_url": "https://example.com/Resona.exe" }]
        });
        let r = parse_release(&v).unwrap();
        assert_eq!(r.url, None);
        assert_eq!(r.sha256, None);
    }

    #[test]
    fn refuses_unverifiable_downloads() {
        let dir = std::env::temp_dir();
        let base = Release {
            version: "9.9.9".into(),
            url: Some(format!("{DOWNLOAD_PREFIX}v9.9.9/Resona.exe")),
            size: 77_000_000,
            sha256: None,
        };
        assert!(download(&base, &dir.join("x.exe")).is_err());
        let tiny = Release {
            size: 1000,
            sha256: Some(SHA.into()),
            ..base.clone()
        };
        assert!(download(&tiny, &dir.join("x.exe")).is_err());
        let no_url = Release {
            url: None,
            sha256: Some(SHA.into()),
            ..base
        };
        assert!(download(&no_url, &dir.join("x.exe")).is_err());
    }

    #[test]
    fn install_dir_matching() {
        let dir = Path::new(r"C:\Users\a\AppData\Local\Resona");
        assert!(same_install_dir(
            r#""C:\Users\a\AppData\Local\Resona""#,
            dir
        ));
        assert!(same_install_dir(r"c:\users\A\AppData\Local\Resona\", dir));
        assert!(!same_install_dir(
            r#""C:\Users\a\AppData\Local\Programs\Resona""#,
            dir
        ));
        assert!(!same_install_dir("", dir));
        assert!(!same_install_dir("\"\"", dir));
    }

    #[test]
    fn wait_without_flag_returns() {
        wait_for_previous(&["resona".into()]);
        wait_for_previous(&["resona".into(), "--after-update".into(), "x".into()]);
    }
}
