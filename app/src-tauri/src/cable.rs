//! Keeps VB-CABLE named for Resona: its microphone shows as "Resona Microphone" in call apps
//! and its extra 16-channel playback device is off (`resona_host::cable`). Tried without admin
//! rights first; when Windows insists, Resona runs itself once more with admin rights
//! (`Resona.exe --cable tidy --elevated`), which shows the UAC prompt.

use resona_host::cable::{self, CableState, Outcome};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// What Settings and the banner show.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct CableView {
    pub installed: bool,
    pub tidy: bool,
    /// The automatic tidy-up at start-up needs admin rights: offer a button for it.
    pub needs_admin: bool,
    pub busy: bool,
    /// The name call apps show for Resona's microphone.
    pub mic_name: &'static str,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Cable {
    view: Mutex<CableView>,
    busy: AtomicBool,
}

fn view_of(s: CableState) -> CableView {
    CableView {
        installed: s.installed,
        tidy: s.tidy,
        mic_name: cable::call_mic_name(s),
        ..Default::default()
    }
}

impl Cable {
    pub fn view(&self) -> CableView {
        self.view.lock().unwrap().clone()
    }

    fn set(&self, app: &AppHandle, v: CableView) {
        *self.view.lock().unwrap() = v.clone();
        let _ = app.emit("cable", v);
    }

    /// Read VB-CABLE's devices again (keeps a pending "needs admin").
    pub fn refresh(&self, app: &AppHandle) -> CableView {
        let mut v = view_of(cable::state());
        {
            let old = self.view.lock().unwrap();
            v.needs_admin = old.needs_admin && v.installed && !v.tidy;
            v.busy = old.busy;
        }
        self.set(app, v.clone());
        v
    }
}

fn op(on: bool) -> &'static str {
    if on {
        "tidy"
    } else {
        "restore"
    }
}

/// Tidy (or restore) VB-CABLE on a worker thread. With `may_prompt`, a change Windows only
/// allows admins gets one UAC prompt; without it the view just says `needs_admin`.
pub fn apply(app: &AppHandle, on: bool, may_prompt: bool) {
    let c = app.state::<Cable>();
    if c.busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut v = c.view();
    v.busy = true;
    v.error = None;
    c.set(app, v);
    let app = app.clone();
    std::thread::Builder::new()
        .name("resona-cable".into())
        .spawn(move || {
            let c = app.state::<Cable>();
            let mut result = cable::set_tidy(on);
            if may_prompt && matches!(result, Ok(Outcome::NeedsAdmin)) {
                result = match crate::vbcable::run_self_elevated(&format!("--cable {}", op(on))) {
                    Ok(Some(code)) => Outcome::from_exit_code(code as i32).ok_or_else(|| {
                        anyhow::anyhow!("renaming VB-CABLE failed (exit code {code})")
                    }),
                    // Said no to Windows' prompt: same as not having asked.
                    Ok(None) => Ok(Outcome::NeedsAdmin),
                    Err(e) => Err(e),
                };
            }
            let mut v = view_of(cable::state());
            match result {
                Ok(Outcome::NeedsAdmin) => v.needs_admin = on && v.installed && !v.tidy,
                Ok(_) => {}
                Err(e) => {
                    log::warn!("VB-CABLE {}: {e:#}", op(on));
                    v.error = Some(format!("{e:#}"));
                }
            }
            c.set(&app, v);
            c.busy.store(false, Ordering::Release);
        })
        .ok();
}

/// After VB-Audio's setup closes: wait for Windows to add the devices, then tidy them (asking
/// for admin rights if needed — the user has just installed a driver, so one more prompt is
/// expected).
pub fn after_install(app: &AppHandle, tidy: bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let c = app.state::<Cable>();
    while !c.refresh(app).installed && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    if tidy && c.view().installed {
        apply(app, true, true);
    }
}

/// At start-up: tidy quietly if the setting is on and Windows allows it without a prompt.
pub fn at_startup(app: &AppHandle, tidy: bool) {
    let app = app.clone();
    std::thread::Builder::new()
        .name("resona-cable-start".into())
        .spawn(move || {
            let v = app.state::<Cable>().refresh(&app);
            if tidy && v.installed && !v.tidy {
                apply(&app, true, false);
            }
        })
        .ok();
}

/// `Resona.exe --cable tidy|restore|status|install [--elevated]`. Without `--elevated`, a change
/// that needs admin rights relaunches itself with them (UAC prompt), as the uninstaller relies on.
pub fn cli(args: &[String]) -> i32 {
    let what = args
        .iter()
        .position(|a| a == "--cable")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .unwrap_or("status");
    let on = match what {
        "tidy" => true,
        "restore" => false,
        "status" => {
            let s = cable::state();
            println!("installed: {}, tidy: {}", s.installed, s.tidy);
            for line in cable::report() {
                println!("{line}");
            }
            return cable::exit::DONE;
        }
        "install" => return install_cli(args),
        _ => return cable::exit::FAILED,
    };
    match cable::set_tidy(on) {
        Ok(Outcome::NeedsAdmin) if !args.iter().any(|a| a == "--elevated") => {
            match crate::vbcable::run_self_elevated(&format!("--cable {what} --elevated")) {
                Ok(Some(code)) => code as i32,
                Ok(None) => cable::exit::NEEDS_ADMIN,
                Err(_) => cable::exit::FAILED,
            }
        }
        Ok(o) => o.exit_code(),
        Err(e) => {
            log::warn!("VB-CABLE {what}: {e:#}");
            cable::exit::FAILED
        }
    }
}

/// `Resona.exe --cable install`, run by `Resona-Setup.exe` and the one-line installer: if
/// VB-CABLE is missing, ask Windows for admin rights once (UAC), download VB-Audio's pack (pinned
/// SHA-256), open VB-Audio's own setup (its licence and *Install Driver* button: VB-CABLE's licence
/// doesn't allow installing it silently from another installer), wait for the devices, then
/// rename them for Resona — all in that one elevated run, so there's no second prompt. With
/// VB-CABLE already there it only tidies. Exit codes: `cable::exit` (`NEEDS_ADMIN`: the user said
/// no to the UAC prompt; `NOT_INSTALLED`: VB-Audio's setup closed without installing).
fn install_cli(args: &[String]) -> i32 {
    let elevated = args.iter().any(|a| a == "--elevated");
    // Settings live with the user's profile, which the elevated copy may not share.
    let tidy = !args.iter().any(|a| a == "--no-tidy") && (elevated || tidy_setting());
    if cable::state().installed {
        return if tidy {
            cli(&["--cable".into(), "tidy".into()])
        } else {
            cable::exit::DONE
        };
    }
    if !elevated {
        let extra = if tidy { "" } else { " --no-tidy" };
        return match crate::vbcable::run_self_elevated(&format!(
            "--cable install --elevated{extra}"
        )) {
            Ok(Some(code)) => code as i32,
            Ok(None) => cable::exit::NEEDS_ADMIN,
            Err(e) => {
                log::warn!("VB-CABLE install: {e:#}");
                cable::exit::FAILED
            }
        };
    }
    let dir = crate::vbcable::work_dir();
    let result = crate::vbcable::download()
        .and_then(|bytes| crate::vbcable::unpack(&bytes, &dir))
        .and_then(|setup| crate::vbcable::run_setup(&setup));
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = result {
        log::warn!("VB-CABLE install: {e:#}");
        return cable::exit::FAILED;
    }
    // The devices show up a few seconds after VB-Audio's setup finishes.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cable::state().installed {
        if Instant::now() >= deadline {
            return cable::exit::NOT_INSTALLED;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if !tidy {
        return cable::exit::DONE;
    }
    match cable::set_tidy(true) {
        Ok(o) => o.exit_code(),
        Err(e) => {
            log::warn!("VB-CABLE tidy after install: {e:#}");
            // VB-CABLE itself is installed; Resona retries the names at start-up.
            cable::exit::DONE
        }
    }
}

/// The "Call apps show Resona Microphone" setting, read straight from the settings file
/// (`%APPDATA%\app.resona.desktop`, where the app keeps it). On by default.
fn tidy_setting() -> bool {
    std::env::var_os("APPDATA")
        .map(|d| {
            resona_host::settings::Settings::load(
                &std::path::Path::new(&d).join("app.resona.desktop"),
            )
            .tidy_cable
        })
        .unwrap_or(true)
}
