//! Resona desktop app: a thin Tauri layer over `resona-host`. The web view only talks to the
//! commands below; audio never leaves the host process and nothing here runs on the audio thread.

use resona_engine::voicecheck::VoiceReport;
use resona_engine::{CalibrationPhase, EngineParams, LatencyReport, Preset, SimpleControls};
use resona_host::diagnostics::Diagnostics;
use resona_host::settings::write_atomic;
use resona_host::{ssid, AudioHost, BackendChoice, Endpoint, HostStatus, PresetStore, Settings};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_opener::OpenerExt;
use update::UpdateInfo;

mod cable;
mod picker;
mod update;
mod vbcable;
pub use update::wait_for_previous;

const VERSION: &str = update::VERSION;
/// First update check after start-up, then the interval between checks (and after a failure).
/// Hourly stays far inside GitHub's 60 unauthenticated API requests per hour per address.
const UPDATE_FIRST: Duration = Duration::from_secs(20);
const UPDATE_EVERY: Duration = Duration::from_secs(3600);
const UPDATE_RETRY: Duration = Duration::from_secs(15 * 60);
/// An installed update restarts the app by itself only after this long with Resona in the tray
/// and no call app using its microphone.
const QUIET_BEFORE_RESTART: Duration = Duration::from_secs(120);
/// The only URLs the UI may ask the host to open.
const URL_ALLOW: [&str; 2] = [
    "https://vb-audio.com/",
    "https://github.com/granterogers/voice_enhancer_microphone",
];

struct Inner {
    settings: Settings,
    presets: PresetStore,
    params: EngineParams,
    params_dirty: bool,
}

pub struct AppState {
    host: Arc<AudioHost>,
    inner: Mutex<Inner>,
    dir: PathBuf,
    tray_mute: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    updater: Updater,
}

/// Background self-update state (see `update.rs`).
struct Updater {
    /// The exe path at start-up: where the new version lands, and what to relaunch.
    exe: Option<PathBuf>,
    staging: PathBuf,
    busy: AtomicBool,
    /// The last cycle failed (network, download or install): try again sooner.
    failed: AtomicBool,
    restarting: AtomicBool,
    info: Mutex<Option<UpdateInfo>>,
    /// "Check now" in Settings: run a cycle at the next pump tick, whatever the schedule.
    check_now: AtomicBool,
    last: Mutex<UpdateCheck>,
}

/// The latest update check, for the line under "Update automatically" in Settings.
#[derive(Serialize, Clone)]
struct UpdateCheck {
    /// Unix time (seconds) the last check finished; `None` before the first.
    checked_at: Option<u64>,
    /// `never`, `checking`, `up_to_date`, `found` (see the `update` event) or `failed`.
    outcome: &'static str,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Serialize)]
struct Snapshot {
    version: &'static str,
    params: EngineParams,
    presets: Vec<Preset>,
    settings: Settings,
    devices: Vec<Endpoint>,
    status: HostStatus,
    latency: LatencyReport,
    update: Option<UpdateInfo>,
}

type R<T> = Result<T, String>;
fn e2s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl AppState {
    fn apply(&self, app: &AppHandle, p: EngineParams) -> EngineParams {
        let p = p.sanitized();
        self.host.controller().set_params(p);
        let mut g = self.inner.lock().unwrap();
        g.params = p;
        g.params_dirty = true;
        drop(g);
        let _ = app;
        p
    }

    fn save_settings(&self, s: &Settings) {
        if let Err(e) = s.save(&self.dir) {
            log::warn!("couldn't save settings: {e:#}");
        }
    }

    fn apply_preset(&self, app: &AppHandle, id: &str) -> R<EngineParams> {
        let (preset, trim, voice_id) = {
            let g = self.inner.lock().unwrap();
            (
                g.presets
                    .get(id)
                    .ok_or_else(|| format!("unknown preset {id}"))?,
                g.params.input_trim_db,
                g.params.voice_id,
            )
        };
        // A preset sets the sound; the mic's input trim belongs to the device and "only my
        // voice" to the user, so both are kept.
        let p = EngineParams {
            input_trim_db: trim,
            voice_id,
            bypass_all: false,
            ..preset.params
        };
        let p = self.apply(app, p);
        let s = {
            let mut g = self.inner.lock().unwrap();
            g.settings.active_preset = id.into();
            g.settings.clone()
        };
        self.save_settings(&s);
        Ok(p)
    }

    fn set_mute(&self, app: &AppHandle, muted: bool) {
        self.host.controller().set_manual_mute(muted);
        if let Some(item) = self.tray_mute.lock().unwrap().as_ref() {
            let _ = item.set_checked(muted);
        }
        if let Some(tray) = app.tray_by_id("main") {
            let _ = tray.set_tooltip(Some(if muted { "Resona — muted" } else { "Resona" }));
        }
    }
}

// ---------------------------------------------------------------- commands

#[tauri::command]
fn snapshot(state: State<'_, AppState>) -> Snapshot {
    let g = state.inner.lock().unwrap();
    Snapshot {
        version: VERSION,
        params: g.params,
        presets: g.presets.all(),
        settings: g.settings.clone(),
        devices: state.host.devices(),
        status: state.host.status(),
        latency: state.host.latency(),
        update: state.updater.info.lock().unwrap().clone(),
    }
}

#[tauri::command]
fn set_params(app: AppHandle, state: State<'_, AppState>, params: EngineParams) {
    state.apply(&app, params);
}

#[tauri::command]
fn set_simple(app: AppHandle, state: State<'_, AppState>, simple: SimpleControls) -> EngineParams {
    let mut p = state.inner.lock().unwrap().params;
    p.apply_simple(simple);
    state.apply(&app, p)
}

#[tauri::command]
fn apply_preset(app: AppHandle, state: State<'_, AppState>, id: String) -> R<EngineParams> {
    state.apply_preset(&app, &id)
}

#[tauri::command]
fn save_preset(state: State<'_, AppState>, name: String, params: EngineParams) -> R<Vec<Preset>> {
    let mut g = state.inner.lock().unwrap();
    let id = g.presets.save(&name, params).map_err(e2s)?;
    g.settings.active_preset = id;
    let s = g.settings.clone();
    let all = g.presets.all();
    drop(g);
    state.save_settings(&s);
    Ok(all)
}

#[tauri::command]
fn delete_preset(state: State<'_, AppState>, id: String) -> R<Vec<Preset>> {
    let mut g = state.inner.lock().unwrap();
    g.presets.delete(&id).map_err(e2s)?;
    Ok(g.presets.all())
}

#[tauri::command]
fn set_mute(app: AppHandle, state: State<'_, AppState>, muted: bool) {
    state.set_mute(&app, muted);
}

#[tauri::command]
fn set_bypass(app: AppHandle, state: State<'_, AppState>, bypass: bool) {
    let mut p = state.inner.lock().unwrap().params;
    p.bypass_all = bypass;
    state.apply(&app, p);
}

#[tauri::command]
fn start_calibration(state: State<'_, AppState>, skip_speech: bool) {
    state.host.start_calibration(skip_speech);
}

#[tauri::command]
fn apply_calibration(app: AppHandle, state: State<'_, AppState>) -> R<EngineParams> {
    let st = state.host.status();
    let delta = st
        .calib_suggested_trim_db
        .ok_or("calibration hasn't finished")?;
    let mut p = state.inner.lock().unwrap().params;
    p.input_trim_db = (p.input_trim_db + delta).clamp(-24.0, 24.0);
    Ok(state.apply(&app, p))
}

#[tauri::command]
fn list_devices(state: State<'_, AppState>) -> Vec<Endpoint> {
    state.host.devices()
}

#[tauri::command]
fn set_capture_device(state: State<'_, AppState>, id: Option<String>) {
    let s = {
        let mut g = state.inner.lock().unwrap();
        g.settings.capture_id = id.clone();
        g.settings.clone()
    };
    state.save_settings(&s);
    state.host.restart(id);
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> Settings {
    let s = settings.sanitized();
    let old = std::mem::replace(&mut state.inner.lock().unwrap().settings, s.clone());
    state.save_settings(&s);
    if old.listen_as != s.listen_as || old.monitor_delay_ms != s.monitor_delay_ms {
        state.host.set_listen(s.listen_as, s.monitor_delay_ms);
    }
    if old.hotkey_mute != s.hotkey_mute || old.hotkey_bypass != s.hotkey_bypass {
        register_hotkeys(&app, &s);
    }
    if old.tidy_cable != s.tidy_cable {
        cable::apply(&app, s.tidy_cable, true);
    }
    if old.advanced != s.advanced {
        fit_main(&app, s.advanced);
    }
    if old.autostart != s.autostart {
        let al = app.autolaunch();
        let r = if s.autostart {
            al.enable()
        } else {
            al.disable()
        };
        if let Err(e) = r {
            log::warn!("autostart: {e}");
        }
    }
    s
}

#[tauri::command]
fn latency(state: State<'_, AppState>) -> LatencyReport {
    state.host.latency()
}

#[tauri::command]
fn record_start(state: State<'_, AppState>) {
    state.host.record_start();
}

#[tauri::command]
fn playback(state: State<'_, AppState>, which: String) -> R<()> {
    state.host.playback(which != "before").map_err(e2s)
}

#[tauri::command]
fn stop_playback(state: State<'_, AppState>) {
    state.host.stop_playback();
}

// ---- voice check: read a script, measure the mic and what Resona does to the voice ----

#[tauri::command]
fn voice_check_start(state: State<'_, AppState>) {
    state
        .host
        .record_start_for(resona_host::host::VOICE_CHECK_SECONDS);
}

#[tauri::command]
fn voice_check_finish(state: State<'_, AppState>) {
    state.host.record_finish();
}

#[tauri::command]
fn voice_check_report(state: State<'_, AppState>) -> R<VoiceReport> {
    let simple = state.inner.lock().unwrap().params.simple();
    state.host.voice_report(simple).map_err(e2s)
}

/// Where saved voice checks go: Documents\Resona.
fn voice_check_root(app: &AppHandle) -> R<std::path::PathBuf> {
    Ok(app.path().document_dir().map_err(e2s)?.join("Resona"))
}

/// Save the take (raw mic, with Resona, report) in a new folder; only when the user asks.
#[tauri::command]
fn voice_check_save(app: AppHandle, state: State<'_, AppState>) -> R<String> {
    let dir = state
        .host
        .save_take(&voice_check_root(&app)?)
        .map_err(e2s)?;
    log::info!("voice check saved");
    Ok(dir.display().to_string())
}

/// Forget the user's voice ("only my voice") on every microphone.
#[tauri::command]
fn forget_voice(state: State<'_, AppState>) {
    state.host.forget_voices();
}

/// Open a saved voice check's folder in Explorer (only folders under Documents\Resona).
#[tauri::command]
fn open_voice_check_folder(app: AppHandle, path: String) -> R<()> {
    let root = voice_check_root(&app)?;
    let p = std::path::PathBuf::from(&path);
    if !p.starts_with(&root) || path.contains("..") {
        return Err("not a voice check folder".into());
    }
    app.opener().open_path(path, None::<&str>).map_err(e2s)
}

#[tauri::command]
fn discard_recording(state: State<'_, AppState>) {
    state.host.discard_recording();
}

#[tauri::command]
fn set_monitor(state: State<'_, AppState>, on: bool) {
    state.host.set_monitor(on);
}

#[tauri::command]
fn set_monitor_raw(state: State<'_, AppState>, raw: bool) {
    state.host.set_monitor_raw(raw);
}

#[tauri::command]
fn export_diagnostics(app: AppHandle, state: State<'_, AppState>) -> R<String> {
    let g = state.inner.lock().unwrap();
    let status = state.host.status();
    let latency = state.host.latency();
    let d = Diagnostics {
        app_version: VERSION,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        cpu_threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        settings: &g.settings,
        params: &g.params,
        status: &status,
        latency: &latency,
        capture_devices: state.host.devices().into_iter().map(|e| e.name).collect(),
        render_devices: state
            .host
            .render_devices()
            .into_iter()
            .map(|e| e.name)
            .collect(),
    };
    let dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().desktop_dir())
        .map_err(e2s)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("resona-diagnostics-{stamp}.json"));
    write_atomic(&path, d.to_json().as_bytes()).map_err(e2s)?;
    Ok(path.display().to_string())
}

/// One VB-CABLE install at a time.
static CABLE_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Clone)]
struct CableProgress {
    /// `downloading`, `installer` (VB-Audio's setup is open), `finished`, `declined` or `failed`.
    phase: &'static str,
    message: Option<String>,
}

/// "Install VB-CABLE": fetch VB-Audio's pack from vb-audio.com, check it, open its setup.
/// Progress arrives as `vbcable` events; Resona picks the cable up by itself once installed.
#[tauri::command]
fn install_vb_cable(app: AppHandle) {
    if CABLE_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::Builder::new()
        .name("resona-vbcable".into())
        .spawn(move || {
            let say = |phase: &'static str, message: Option<String>| {
                let _ = app.emit("vbcable", CableProgress { phase, message });
            };
            say("downloading", None);
            let dir = vbcable::work_dir();
            let result = vbcable::download()
                .and_then(|bytes| vbcable::unpack(&bytes, &dir))
                .and_then(|setup| {
                    say("installer", None);
                    vbcable::run_setup(&setup)
                });
            let _ = std::fs::remove_dir_all(&dir);
            match result {
                Ok(vbcable::SetupResult::Closed) => {
                    say("finished", None);
                    let tidy = app
                        .state::<AppState>()
                        .inner
                        .lock()
                        .unwrap()
                        .settings
                        .tidy_cable;
                    cable::after_install(&app, tidy);
                }
                Ok(vbcable::SetupResult::Declined) => say("declined", None),
                Err(e) => {
                    log::warn!("VB-CABLE install failed: {e:#}");
                    say("failed", Some(format!("{e:#}")));
                }
            }
            let _ = app.emit("status", app.state::<AppState>().host.status());
            CABLE_BUSY.store(false, Ordering::Release);
        })
        .ok();
}

/// VB-CABLE as Settings shows it (read again from Windows).
#[tauri::command]
fn cable_view(app: AppHandle) -> cable::CableView {
    app.state::<cable::Cable>().refresh(&app)
}

/// "Tidy up" on the banner / in Settings: rename VB-CABLE now, asking for admin rights if needed.
#[tauri::command]
fn tidy_cable_now(app: AppHandle) {
    cable::apply(&app, true, true);
}

#[tauri::command]
fn update_check_state(state: State<'_, AppState>) -> UpdateCheck {
    state.updater.last.lock().unwrap().clone()
}

/// "Check now" in Settings (works with automatic updates off too: the user asked).
#[tauri::command]
fn check_updates_now(state: State<'_, AppState>) {
    state.updater.check_now.store(true, Ordering::Release);
}

/// "Restart now" on the update banner: start the installed version and exit.
#[tauri::command]
fn restart_for_update(app: AppHandle, state: State<'_, AppState>) -> R<()> {
    let ready = matches!(&*state.updater.info.lock().unwrap(), Some(i) if i.ready);
    if !ready {
        return Err("no update is installed".into());
    }
    relaunch_updated(&app, false).map_err(e2s)
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> R<()> {
    let settings_page = url == "ms-settings:privacy-microphone" || url == "ms-settings:sound";
    if !settings_page && !URL_ALLOW.iter().any(|p| url.starts_with(p)) {
        return Err("URL not allowed".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(e2s)
}

// ---------------------------------------------------------------- background work

fn toggle_mute(app: &AppHandle) {
    let state = app.state::<AppState>();
    let m = !state.host.controller().manual_mute();
    state.set_mute(app, m);
    let _ = app.emit("status", state.host.status());
}

fn toggle_bypass(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (mut p, id) = {
        let g = state.inner.lock().unwrap();
        (g.params, g.settings.active_preset.clone())
    };
    p.bypass_all = !p.bypass_all;
    let p = state.apply(app, p);
    let _ = app.emit(
        "params",
        serde_json::json!({ "params": p, "preset_id": id }),
    );
}

fn register_hotkeys(app: &AppHandle, s: &Settings) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    for (acc, which) in [(&s.hotkey_mute, 0u8), (&s.hotkey_bypass, 1u8)] {
        let Ok(sc) = acc.parse::<Shortcut>() else {
            log::warn!("invalid hotkey {acc}");
            continue;
        };
        let r = gs.on_shortcut(sc, move |app, _sc, ev| {
            if ev.state() == ShortcutState::Pressed {
                if which == 0 {
                    toggle_mute(app);
                } else {
                    toggle_bypass(app);
                }
            }
        });
        if let Err(e) = r {
            log::warn!("couldn't register {acc}: {e}");
        }
    }
}

/// The window has a fixed size (it can't be resized or maximized; its content scrolls): the
/// main column, plus the Advanced panel beside it when that's on.
const MAIN_WIDTH: f64 = 440.0;
const ADVANCED_WIDTH: f64 = 480.0;
const MAIN_HEIGHT: f64 = 720.0;

fn fit_main(app: &AppHandle, advanced: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let width = MAIN_WIDTH + if advanced { ADVANCED_WIDTH } else { 0.0 };
        // A window the user can't resize can still be sized from code.
        let _ = w.set_size(tauri::LogicalSize::new(width, MAIN_HEIGHT));
        let _ = w.set_maximizable(false);
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Tray left-click: bring the window up, or put it away if it's already in front.
fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if main_visible(app) && w.is_focused().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Resona", true, None::<&str>)?;
    let devices = MenuItem::with_id(
        app,
        "devices",
        "Microphone and speakers…",
        true,
        None::<&str>,
    )?;
    let mute = CheckMenuItem::with_id(app, "mute", "Mute microphone", true, false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Resona", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &devices,
            &mute,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    *app.state::<AppState>().tray_mute.lock().unwrap() = Some(mute);
    let mut b = TrayIconBuilder::with_id("main")
        .tooltip("Resona")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "devices" => {
                show_main(app);
                let _ = app.emit_to("main", "show-devices", ());
            }
            "mute" => toggle_mute(app),
            "quit" => {
                app.state::<AppState>().host.shutdown();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                // Left-click: open Resona's window, or hide it if it's in front (right-click: the
                // menu). One window has everything, including the microphone and speakers.
                toggle_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

/// The main window is on screen (not hidden to the tray, not minimised).
pub(crate) fn main_visible(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

/// Meters at ~30 Hz, status at 1 Hz, SSID every 5 s, params persisted every 2 s when changed,
/// and (if enabled) an update check every few hours.
fn spawn_pumps(app: AppHandle, stop: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("resona-ui-pump".into())
        .spawn(move || {
            let state = app.state::<AppState>();
            let mut last_status = Instant::now() - Duration::from_secs(10);
            let mut last_ssid = Instant::now() - Duration::from_secs(60);
            let mut last_save = Instant::now();
            let started = Instant::now();
            let mut next_update = started + UPDATE_FIRST;
            let mut quiet_since: Option<Instant> = None;
            let mut cur_ssid: Option<String> = None;
            let mut calibrating = false;
            while !stop.load(Ordering::Acquire) {
                if let Some(m) = state.host.poll_meters() {
                    let _ = app.emit("meters", m);
                }
                // Status once a second; 5× a second during a calibration so its progress moves.
                let status_every = if calibrating {
                    Duration::from_millis(200)
                } else {
                    Duration::from_secs(1)
                };
                if last_status.elapsed() >= status_every {
                    last_status = Instant::now();
                    // Meters run while the window shows them.
                    state.host.set_ui_visible(main_visible(&app));
                    let st = state.host.status();
                    calibrating = matches!(
                        st.calibration,
                        CalibrationPhase::Silence | CalibrationPhase::Speech
                    );
                    let _ = app.emit("status", st);
                }
                if last_ssid.elapsed() >= Duration::from_secs(5) {
                    last_ssid = Instant::now();
                    let now = ssid::current_ssid();
                    if now != cur_ssid {
                        cur_ssid = now.clone();
                        state.host.set_ssid(now.clone());
                        let rule = now.as_deref().and_then(|s| {
                            let g = state.inner.lock().unwrap();
                            ssid::rule_for(&g.settings.ssid_rules, s)
                                .filter(|r| r.preset_id != g.settings.active_preset)
                                .map(|r| r.preset_id.clone())
                        });
                        if let Some(id) = rule {
                            if let Ok(p) = state.apply_preset(&app, &id) {
                                let _ = app.emit(
                                    "params",
                                    serde_json::json!({ "params": p, "preset_id": id }),
                                );
                            }
                        }
                    }
                }
                if last_save.elapsed() >= Duration::from_secs(2) {
                    last_save = Instant::now();
                    let mut g = state.inner.lock().unwrap();
                    if g.params_dirty {
                        g.params_dirty = false;
                        let p = EngineParams {
                            bypass_all: false,
                            ..g.params
                        };
                        drop(g);
                        if let Ok(j) = serde_json::to_string_pretty(&p) {
                            let _ = write_atomic(&state.dir.join("params.json"), j.as_bytes());
                        }
                    }
                }
                if state.updater.failed.swap(false, Ordering::AcqRel) {
                    next_update = next_update.min(Instant::now() + UPDATE_RETRY);
                }
                let auto_update = state.inner.lock().unwrap().settings.auto_update;
                let manual = state.updater.check_now.load(Ordering::Acquire);
                if (manual || (auto_update && Instant::now() >= next_update))
                    && !state.updater.busy.swap(true, Ordering::AcqRel)
                {
                    state.updater.check_now.store(false, Ordering::Release);
                    next_update = Instant::now() + UPDATE_EVERY;
                    let app2 = app.clone();
                    std::thread::Builder::new()
                        .name("resona-update".into())
                        .spawn(move || run_update(&app2))
                        .ok();
                }
                // An installed update takes over at a quiet moment: window in the tray and no
                // call app recording from Resona's microphone for a couple of minutes.
                if last_status.elapsed() < Duration::from_millis(40) {
                    let ready = matches!(&*state.updater.info.lock().unwrap(), Some(i) if i.ready);
                    let hidden = app
                        .get_webview_window("main")
                        .and_then(|w| w.is_visible().ok())
                        .map(|v| !v)
                        .unwrap_or(false);
                    let quiet = ready && hidden && state.host.status().live_in.is_empty();
                    match (quiet, quiet_since) {
                        (false, _) => quiet_since = None,
                        (true, None) => quiet_since = Some(Instant::now()),
                        (true, Some(t)) if t.elapsed() >= QUIET_BEFORE_RESTART => {
                            quiet_since = None;
                            if let Err(e) = relaunch_updated(&app, true) {
                                log::warn!("update restart failed: {e}");
                            }
                        }
                        _ => {}
                    }
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        })
        .expect("spawn ui pump");
}

/// One update cycle (on the `resona-update` thread): check, then download, verify and install.
/// A newer version that can't be installed here is still announced so the user can fetch it.
fn run_update(app: &AppHandle) {
    let state = app.state::<AppState>();
    let u = &state.updater;
    let announce = |info: UpdateInfo| {
        *u.info.lock().unwrap() = Some(info.clone());
        let _ = app.emit("update", info);
    };
    let report = |outcome: &'static str| {
        let c = UpdateCheck {
            checked_at: if outcome == "checking" {
                u.last.lock().unwrap().checked_at
            } else {
                Some(unix_now())
            },
            outcome,
        };
        *u.last.lock().unwrap() = c.clone();
        let _ = app.emit("update-check", c);
    };
    report("checking");
    let already = u.info.lock().unwrap().clone();
    let result = update::check();
    report(match &result {
        Ok(Some(_)) => "found",
        Ok(None) => "up_to_date",
        Err(_) => "failed",
    });
    match result {
        Ok(Some(r))
            if already
                .as_ref()
                .is_some_and(|i| i.ready && i.version == r.version) => {}
        // A release is published a few minutes before its exe and checksum are attached.
        Ok(Some(r)) if r.url.is_none() || r.sha256.is_none() => {
            log::info!("Resona {} isn't downloadable yet", r.version);
            u.failed.store(true, Ordering::Release);
        }
        Ok(Some(r)) => {
            let can_install = update::supported() && u.exe.is_some() && r.url.is_some();
            if can_install {
                log::info!("installing Resona {}", r.version);
                match update::install(&r, &u.staging) {
                    Ok(()) => {
                        log::info!(
                            "Resona {} installed; it starts at the next launch",
                            r.version
                        );
                        announce(UpdateInfo {
                            version: r.version,
                            ready: true,
                        });
                    }
                    Err(e) => {
                        log::warn!("update to {} failed: {e:#}", r.version);
                        u.failed.store(true, Ordering::Release);
                        announce(UpdateInfo {
                            version: r.version,
                            ready: false,
                        });
                    }
                }
            } else {
                announce(UpdateInfo {
                    version: r.version,
                    ready: false,
                });
            }
        }
        Ok(None) => {}
        Err(e) => {
            log::info!("update check failed: {e:#}");
            u.failed.store(true, Ordering::Release);
        }
    }
    u.busy.store(false, Ordering::Release);
}

/// Start the installed version (it waits for this process to exit) and quit.
fn relaunch_updated(app: &AppHandle, hidden: bool) -> anyhow::Result<()> {
    let state = app.state::<AppState>();
    let exe = state
        .updater
        .exe
        .clone()
        .ok_or_else(|| anyhow::anyhow!("executable path unknown"))?;
    if state.updater.restarting.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    if let Err(e) = update::relaunch(&exe, hidden) {
        state.updater.restarting.store(false, Ordering::Release);
        return Err(e.into());
    }
    state.host.shutdown();
    app.exit(0);
    Ok(())
}

fn load_params(dir: &std::path::Path, settings: &Settings, presets: &PresetStore) -> EngineParams {
    let from_file = std::fs::read_to_string(dir.join("params.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<EngineParams>(&s).ok());
    let p = from_file
        .or_else(|| presets.get(&settings.active_preset).map(|p| p.params))
        .unwrap_or_default();
    EngineParams {
        bypass_all: false,
        ..p
    }
    .sanitized()
}

// ---------------------------------------------------------------- entry points

/// `resona --self-test [--seconds N]`: exit 0 on pass. Output goes to stdout (when redirected) and
/// to `%TEMP%\resona-self-test.txt`.
pub fn self_test(args: &[String]) -> i32 {
    let secs = args
        .iter()
        .position(|a| a == "--seconds")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(5.0);
    let r = resona_host::selftest::run(secs);
    let text = r.lines.join("\n") + "\n";
    print!("{text}");
    let _ = std::fs::write(std::env::temp_dir().join("resona-self-test.txt"), &text);
    if r.pass {
        0
    } else {
        1
    }
}

/// `resona --cable tidy|restore|status`: rename VB-CABLE for Resona or back (used by the
/// uninstaller and the elevated helper). Exit codes in `resona_host::cable::exit`.
pub fn cable_cli(args: &[String]) -> i32 {
    cable::cli(args)
}

/// `resona --apply-update <exe>`: replace this exe with `<exe>` the way a background update does
/// (used by the CI smoke test). Exit 0 on success.
pub fn apply_update_cli(args: &[String]) -> i32 {
    let Some(path) = args
        .iter()
        .position(|a| a == "--apply-update")
        .and_then(|i| args.get(i + 1))
    else {
        return 2;
    };
    match update::apply_local(std::path::Path::new(path)) {
        Ok(()) => {
            println!("replaced with {path}");
            0
        }
        Err(e) => {
            println!("update failed: {e:#}");
            1
        }
    }
}

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let minimized = std::env::args().any(|a| a == "--minimized");
    let demo = std::env::args().any(|a| a == "--demo");
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let local = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| dir.clone());
            let settings = Settings::load(&dir);
            let presets = PresetStore::open(dir.join("presets"));
            let params = load_params(&dir, &settings, &presets);
            let host = AudioHost::start(
                params,
                if demo {
                    BackendChoice::Demo
                } else {
                    BackendChoice::Auto
                },
                settings.capture_id.clone(),
            )
            .map_err(|e| -> Box<dyn std::error::Error> { format!("{e:#}").into() })?;
            let first_run = !settings.onboarded;
            let start_hidden = (minimized || settings.start_minimized) && !first_run;
            if first_run && settings.autostart {
                let _ = app.autolaunch().enable();
            }
            register_hotkeys(app.handle(), &settings);
            fit_main(app.handle(), settings.advanced);
            let tidy_cable = settings.tidy_cable;
            host.set_listen(settings.listen_as, settings.monitor_delay_ms);
            host.set_voice_dir(&dir);
            app.manage(AppState {
                host,
                inner: Mutex::new(Inner {
                    settings,
                    presets,
                    params,
                    params_dirty: false,
                }),
                dir,
                tray_mute: Mutex::new(None),
                updater: Updater {
                    exe: std::env::current_exe().ok(),
                    staging: update::staging_dir(&local),
                    busy: AtomicBool::new(false),
                    failed: AtomicBool::new(false),
                    restarting: AtomicBool::new(false),
                    info: Mutex::new(None),
                    check_now: AtomicBool::new(false),
                    last: Mutex::new(UpdateCheck {
                        checked_at: None,
                        outcome: "never",
                    }),
                },
            });
            app.manage(cable::Cable::default());
            if !demo {
                cable::at_startup(app.handle(), tidy_cable);
            }
            app.manage(picker::Picker::new(demo));
            picker::spawn_levels(app.handle().clone());
            build_tray(app.handle())?;
            spawn_pumps(app.handle().clone(), stop2.clone());
            if !start_hidden {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, ev| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = ev {
                let app = window.app_handle();
                let keep = app
                    .state::<AppState>()
                    .inner
                    .lock()
                    .unwrap()
                    .settings
                    .close_to_tray;
                if keep {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            set_params,
            set_simple,
            apply_preset,
            save_preset,
            delete_preset,
            set_mute,
            set_bypass,
            start_calibration,
            apply_calibration,
            list_devices,
            set_capture_device,
            save_settings,
            latency,
            record_start,
            playback,
            stop_playback,
            set_monitor,
            voice_check_start,
            voice_check_finish,
            voice_check_report,
            voice_check_save,
            open_voice_check_folder,
            forget_voice,
            set_monitor_raw,
            discard_recording,
            export_diagnostics,
            open_url,
            restart_for_update,
            update_check_state,
            install_vb_cable,
            cable_view,
            tidy_cable_now,
            check_updates_now,
            picker::picker_state,
            picker::pick_input,
            picker::pick_output,
            picker::set_device_volume,
            picker::set_device_mute,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Resona")
        .run(move |app, ev| {
            if let tauri::RunEvent::Exit = ev {
                stop.store(true, Ordering::Release);
                if let Some(s) = app.try_state::<AppState>() {
                    s.host.shutdown();
                }
            }
        });
}
