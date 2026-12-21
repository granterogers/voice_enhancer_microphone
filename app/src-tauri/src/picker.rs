//! Microphone and speaker selection in the main window ("Microphone & speakers"): switches the
//! Windows default microphone and speakers and sets their volume. The device logic lives in
//! `resona_host::picker`; this file owns the commands and the level meter thread.
//!
//! Until 1.3.1 this was a separate pop-up window above the tray. Now there is one window with
//! everything in it, and the tray icon opens it.

use crate::{main_visible, AppState, R};
use resona_host::picker::{self as hp, DeviceBackend, DeviceKind, PickerState};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

/// Device level meters while the main window is on screen.
const LEVELS_EVERY: Duration = Duration::from_millis(66);

pub struct Picker {
    backend: Box<dyn DeviceBackend>,
    /// Devices whose levels the meter thread reads (set each time the list is read).
    ids: Arc<Mutex<Vec<String>>>,
}

impl Picker {
    pub fn new(demo: bool) -> Self {
        Self {
            backend: hp::backend(demo),
            ids: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// Reads every listed device's peak level ~15×/s, only while the main window is on screen.
pub fn spawn_levels(app: AppHandle) {
    let ids = app.state::<Picker>().ids.clone();
    std::thread::Builder::new()
        .name("resona-device-levels".into())
        .spawn(move || loop {
            std::thread::sleep(LEVELS_EVERY);
            if !main_visible(&app) {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            let list = ids.lock().unwrap().clone();
            if list.is_empty() {
                continue;
            }
            let peaks = app.state::<Picker>().backend.peaks(&list);
            let map: serde_json::Map<String, serde_json::Value> = peaks
                .into_iter()
                .map(|(id, p)| (id, serde_json::json!(p)))
                .collect();
            let _ = app.emit_to("main", "picker-levels", map);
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
