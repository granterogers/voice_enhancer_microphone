//! The tray device picker: a small undecorated window above the clock (left-click on Resona's
//! tray icon) that switches the Windows default microphone and speakers and sets their volume.
//! The device logic lives in `resona_host::picker`; this file owns the window.
//!
//! The show/hide behaviour follows fluent-sound-switcher's flyout (MIT, see
//! THIRD_PARTY_NOTICES.md): bottom-right of the work area on the monitor under the cursor, hidden
//! when it loses focus, and a guard for the Windows 11 tray sequence where clicking the icon of an
//! open flyout first blurs it (hiding it) and then delivers the click (which would reopen it).

use crate::{show_main, AppState, R};
use resona_host::picker::{self as hp, DeviceBackend, DeviceKind, PickerState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};

pub const LABEL: &str = "picker";
const WIDTH: f64 = 340.0;
/// Gap between the card and the taskbar / screen edge (logical px).
const MARGIN: f64 = 12.0;
/// A tray click this soon after a blur-hide is the click that caused it: stay closed.
const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// Level meters while the picker is open.
const LEVELS_EVERY: Duration = Duration::from_millis(66);

pub struct Picker {
    backend: Box<dyn DeviceBackend>,
    hidden_at: Mutex<Option<Instant>>,
    open: Arc<AtomicBool>,
    /// Devices whose levels the meter thread reads (set each time the list is read).
    ids: Arc<Mutex<Vec<String>>>,
}

impl Picker {
    pub fn new(demo: bool) -> Self {
        Self {
            backend: hp::backend(demo),
            hidden_at: Mutex::new(None),
            open: Arc::new(AtomicBool::new(false)),
            ids: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// Create the (hidden) picker window once at start-up.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("picker.html".into()))
        .title("Resona — devices")
        .inner_size(WIDTH, 420.0)
        .resizable(false)
        .decorations(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .visible(false)
        .background_color(tauri::window::Color(0x12, 0x15, 0x1c, 0xff))
        .theme(Some(tauri::Theme::Dark))
        .build()?;
    let app2 = app.clone();
    w.on_window_event(move |ev| match ev {
        WindowEvent::Focused(false) => hide(&app2),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(&app2);
        }
        _ => {}
    });
    spawn_levels(app.clone());
    Ok(())
}

/// Left-click on the tray icon.
pub fn toggle(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    if w.is_visible().unwrap_or(false) {
        hide(app);
        return;
    }
    let p = app.state::<Picker>();
    let just_hidden = p
        .hidden_at
        .lock()
        .unwrap()
        .is_some_and(|t| t.elapsed() < REOPEN_GUARD);
    if !just_hidden {
        show(app);
    }
}

pub fn show(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    place(app);
    let _ = w.show();
    let _ = w.set_focus();
    app.state::<Picker>().open.store(true, Ordering::Release);
    // The card shows Resona's live meters: wake metering now rather than at the next 1 s tick.
    let state = app.state::<AppState>();
    state.host.set_ui_visible(true);
    let _ = app.emit_to(LABEL, "status", state.host.status());
    let _ = app.emit_to(LABEL, "picker-opened", ());
}

/// The card is on screen (Resona keeps metering for it, as for the main window).
pub fn is_open(app: &AppHandle) -> bool {
    app.try_state::<Picker>()
        .is_some_and(|p| p.open.load(Ordering::Acquire))
}

pub fn hide(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        let p = app.state::<Picker>();
        *p.hidden_at.lock().unwrap() = Some(Instant::now());
        p.open.store(false, Ordering::Release);
    }
}

/// Bottom-right corner of the work area (the screen minus the taskbar) of the monitor under the
/// cursor — where Windows' own quick settings and volume flyouts open.
fn place(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|c| app.monitor_from_point(c.x, c.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    let (Some(m), Ok(size)) = (monitor, w.outer_size()) else {
        return;
    };
    let wa = m.work_area();
    let margin = (MARGIN * m.scale_factor()).round() as i32;
    let x = wa.position.x + wa.size.width as i32 - size.width as i32 - margin;
    let y = wa.position.y + wa.size.height as i32 - size.height as i32 - margin;
    let _ = w.set_position(PhysicalPosition::new(
        x.max(wa.position.x),
        y.max(wa.position.y),
    ));
}

/// Reads every listed device's peak level ~15×/s, only while the picker is open.
fn spawn_levels(app: AppHandle) {
    let p = app.state::<Picker>();
    let open = p.open.clone();
    let ids = p.ids.clone();
    std::thread::Builder::new()
        .name("resona-picker-levels".into())
        .spawn(move || loop {
            std::thread::sleep(LEVELS_EVERY);
            if !open.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            let list = ids.lock().unwrap().clone();
            let peaks = app.state::<Picker>().backend.peaks(&list);
            let map: serde_json::Map<String, serde_json::Value> = peaks
                .into_iter()
                .map(|(id, p)| (id, serde_json::json!(p)))
                .collect();
            let _ = app.emit_to(LABEL, "picker-levels", map);
        })
        .ok();
}

fn current_state(state: &AppState, p: &Picker) -> PickerState {
    let pinned = state.inner.lock().unwrap().settings.capture_id.clone();
    let s = hp::state(p.backend.as_ref(), pinned.as_deref());
    *p.ids.lock().unwrap() = s
        .inputs
        .iter()
        .chain(s.outputs.iter())
        .map(|d| d.id.clone())
        .collect();
    s
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub fn picker_state(state: State<'_, AppState>, p: State<'_, Picker>) -> PickerState {
    current_state(&state, &p)
}

/// Make a microphone the Windows default. A real mic also becomes the one Resona cleans (Resona
/// follows the default); choosing Resona's cleaned voice keeps Resona on the mic it had, since
/// Resona must never listen to its own output.
#[tauri::command]
pub fn pick_input(state: State<'_, AppState>, p: State<'_, Picker>, id: String) -> R<PickerState> {
    let before = current_state(&state, &p);
    let target = before
        .inputs
        .iter()
        .find(|d| d.id == id)
        .ok_or("that microphone isn't available")?;
    let pin = if target.kind == DeviceKind::Resona {
        // Keep listening to the real mic Resona uses now.
        let pinned = state.inner.lock().unwrap().settings.capture_id.clone();
        pinned.or_else(|| hp::volume_mic(&before.inputs, None).map(|d| d.id.clone()))
    } else {
        None
    };
    p.backend.set_default(&id).map_err(|e| format!("{e:#}"))?;
    let (changed, settings) = {
        let mut g = state.inner.lock().unwrap();
        let changed = g.settings.capture_id != pin;
        g.settings.capture_id = pin.clone();
        (changed, g.settings.clone())
    };
    if changed {
        state.save_settings(&settings);
        state.host.restart(pin);
    }
    Ok(current_state(&state, &p))
}

/// Make a playback device the Windows default (never VB-CABLE's input: the picker doesn't list it).
#[tauri::command]
pub fn pick_output(state: State<'_, AppState>, p: State<'_, Picker>, id: String) -> R<PickerState> {
    let before = current_state(&state, &p);
    if !before.outputs.iter().any(|d| d.id == id) {
        return Err("that playback device isn't available".into());
    }
    p.backend.set_default(&id).map_err(|e| format!("{e:#}"))?;
    Ok(current_state(&state, &p))
}

#[tauri::command]
pub fn set_device_volume(p: State<'_, Picker>, id: String, level: f32) -> R<()> {
    p.backend
        .set_volume(&id, level)
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn set_device_mute(p: State<'_, Picker>, id: String, muted: bool) -> R<()> {
    p.backend.set_mute(&id, muted).map_err(|e| format!("{e:#}"))
}

/// The card measured its content: size the window to it and keep it in the corner.
#[tauri::command]
pub fn picker_fit(app: AppHandle, height: f64) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.set_size(LogicalSize::new(WIDTH, height.clamp(160.0, 900.0)));
        place(&app);
    }
}

#[tauri::command]
pub fn picker_hide(app: AppHandle) {
    hide(&app);
}

#[tauri::command]
pub fn picker_open_main(app: AppHandle) {
    hide(&app);
    show_main(&app);
}
