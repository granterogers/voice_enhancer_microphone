//! The tray device picker: which microphones and speakers to offer, which is the Windows default,
//! and the volume of the two that matter. Switching sets the **Windows default device** (every
//! role), so apps set to "Default" follow it.
//!
//! VB-CABLE is special-cased: its capture side ("CABLE Output", what Teams/Zoom record from) is
//! offered first as "Resona (cleaned voice)" — making it the default sends every app Resona's
//! output — while its render side ("CABLE Input") is never offered as a speaker, because playing
//! sound into it would send that sound into the call.
//!
//! The list logic is plain Rust and unit-tested on every OS; on Windows the data comes from
//! `resona_wasapi::win`, elsewhere (and in demo mode) from an in-memory stand-in.

use resona_wasapi::apps::{is_vb_cable_capture, is_vb_cable_render};
use resona_wasapi::Endpoint;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// VB-CABLE's output: Resona's cleaned voice.
    Resona,
    Mic,
    Headset,
    Speakers,
    Headphones,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PickerDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    /// The Windows default for its direction.
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VolumeState {
    pub device_id: String,
    pub device_name: String,
    /// 0..1, as Windows' own volume slider.
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PickerState {
    pub inputs: Vec<PickerDevice>,
    pub outputs: Vec<PickerDevice>,
    /// The real microphone's volume: the default mic, or — when the default is Resona's cleaned
    /// voice — the mic Resona listens to (CABLE Output's own volume would only scale Resona).
    pub input_volume: Option<VolumeState>,
    pub output_volume: Option<VolumeState>,
}

/// Display name for an endpoint: "Microphone (Shure MV7)" → "Shure MV7"; VB-CABLE's output is
/// "Resona (cleaned voice)".
pub fn display_name(ep_name: &str, kind: DeviceKind) -> String {
    if kind == DeviceKind::Resona {
        return "Resona (cleaned voice)".into();
    }
    // Windows names endpoints "<role> (<hardware>)"; the hardware name is the useful part,
    // unless the role is all there is.
    if let (Some(open), true) = (ep_name.find(" ("), ep_name.ends_with(')')) {
        let inner = &ep_name[open + 2..ep_name.len() - 1];
        if !inner.trim().is_empty() {
            return inner.to_string();
        }
    }
    ep_name.to_string()
}

/// Build the picker's lists from the raw endpoint lists and the Windows defaults.
pub fn build_lists(
    captures: &[Endpoint],
    renders: &[Endpoint],
    default_capture: Option<&str>,
    default_render: Option<&str>,
) -> (Vec<PickerDevice>, Vec<PickerDevice>) {
    let mut inputs: Vec<PickerDevice> = captures
        .iter()
        .map(|e| {
            let kind = if is_vb_cable_capture(&e.name) {
                DeviceKind::Resona
            } else if e.is_headphones {
                DeviceKind::Headset
            } else {
                DeviceKind::Mic
            };
            PickerDevice {
                id: e.id.clone(),
                name: display_name(&e.name, kind),
                kind,
                is_default: default_capture == Some(e.id.as_str()),
            }
        })
        .collect();
    // Resona first, then the rest by name (stable across refreshes).
    inputs.sort_by(|a, b| {
        (a.kind != DeviceKind::Resona, a.name.to_lowercase())
            .cmp(&(b.kind != DeviceKind::Resona, b.name.to_lowercase()))
    });
    let mut outputs: Vec<PickerDevice> = renders
        .iter()
        .filter(|e| !is_vb_cable_render(&e.name))
        .map(|e| {
            let kind = if e.is_headphones {
                DeviceKind::Headphones
            } else {
                DeviceKind::Speakers
            };
            PickerDevice {
                id: e.id.clone(),
                name: display_name(&e.name, kind),
                kind,
                is_default: default_render == Some(e.id.as_str()),
            }
        })
        .collect();
    outputs.sort_by_key(|d| d.name.to_lowercase());
    (inputs, outputs)
}

/// Which microphone's volume the picker shows: the default mic if it's a real one, otherwise
/// the one Resona listens to (`resona_mic`), otherwise the first real mic.
pub fn volume_mic<'a>(
    inputs: &'a [PickerDevice],
    resona_mic: Option<&str>,
) -> Option<&'a PickerDevice> {
    let real = |d: &&PickerDevice| d.kind != DeviceKind::Resona;
    inputs
        .iter()
        .filter(real)
        .find(|d| d.is_default)
        .or_else(|| resona_mic.and_then(|id| inputs.iter().filter(real).find(|d| d.id == id)))
        .or_else(|| inputs.iter().find(real))
}

/// The device behind the picker: Windows, or an in-memory demo.
pub trait DeviceBackend: Send + Sync {
    fn captures(&self) -> Vec<Endpoint>;
    fn renders(&self) -> Vec<Endpoint>;
    fn default_capture(&self) -> Option<String>;
    fn default_render(&self) -> Option<String>;
    fn set_default(&self, id: &str) -> anyhow::Result<()>;
    fn volume(&self, id: &str) -> anyhow::Result<(f32, bool)>;
    fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()>;
    fn set_mute(&self, id: &str, muted: bool) -> anyhow::Result<()>;
    fn peaks(&self, ids: &[String]) -> Vec<(String, f32)>;
}

pub fn state(b: &dyn DeviceBackend, resona_mic: Option<&str>) -> PickerState {
    let (inputs, outputs) = build_lists(
        &b.captures(),
        &b.renders(),
        b.default_capture().as_deref(),
        b.default_render().as_deref(),
    );
    let vol = |d: Option<&PickerDevice>| {
        d.and_then(|d| {
            b.volume(&d.id).ok().map(|(level, muted)| VolumeState {
                device_id: d.id.clone(),
                device_name: d.name.clone(),
                level,
                muted,
            })
        })
    };
    let input_volume = vol(volume_mic(&inputs, resona_mic));
    let output_volume = vol(outputs.iter().find(|d| d.is_default));
    PickerState {
        inputs,
        outputs,
        input_volume,
        output_volume,
    }
}

#[cfg(windows)]
pub struct WindowsDevices;

#[cfg(windows)]
impl DeviceBackend for WindowsDevices {
    fn captures(&self) -> Vec<Endpoint> {
        resona_wasapi::win::capture_endpoints().unwrap_or_default()
    }
    fn renders(&self) -> Vec<Endpoint> {
        resona_wasapi::win::render_endpoints().unwrap_or_default()
    }
    fn default_capture(&self) -> Option<String> {
        resona_wasapi::win::default_capture_id()
    }
    fn default_render(&self) -> Option<String> {
        resona_wasapi::win::default_render_id()
    }
    fn set_default(&self, id: &str) -> anyhow::Result<()> {
        resona_wasapi::win::set_default_device(id)
    }
    fn volume(&self, id: &str) -> anyhow::Result<(f32, bool)> {
        resona_wasapi::win::device_volume(id)
    }
    fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> {
        resona_wasapi::win::set_device_volume(id, level)
    }
    fn set_mute(&self, id: &str, muted: bool) -> anyhow::Result<()> {
        resona_wasapi::win::set_device_mute(id, muted)
    }
    fn peaks(&self, ids: &[String]) -> Vec<(String, f32)> {
        resona_wasapi::win::device_peaks(ids)
    }
}

/// Demo devices (non-Windows builds and `--demo`): switching and volume work in memory.
pub struct DemoDevices {
    inner: std::sync::Mutex<DemoState>,
}

struct DemoState {
    captures: Vec<Endpoint>,
    renders: Vec<Endpoint>,
    default_capture: String,
    default_render: String,
    volumes: std::collections::HashMap<String, (f32, bool)>,
}

impl Default for DemoDevices {
    fn default() -> Self {
        let ep = |id: &str, name: &str, hp: bool| Endpoint {
            id: id.into(),
            name: name.into(),
            is_default: false,
            is_headphones: hp,
        };
        Self {
            inner: std::sync::Mutex::new(DemoState {
                captures: vec![
                    ep("mic-usb", "Microphone (Shure MV7)", false),
                    ep("mic-laptop", "Microphone Array (Realtek(R) Audio)", false),
                    ep("mic-headset", "Headset (Jabra Evolve2 65)", true),
                    ep("cable-out", "CABLE Output (VB-Audio Virtual Cable)", false),
                ],
                renders: vec![
                    ep("spk-laptop", "Speakers (Realtek(R) Audio)", false),
                    ep("spk-headset", "Headphones (Jabra Evolve2 65)", true),
                    ep("cable-in", "CABLE Input (VB-Audio Virtual Cable)", false),
                ],
                default_capture: "mic-usb".into(),
                default_render: "spk-laptop".into(),
                volumes: Default::default(),
            }),
        }
    }
}

impl DeviceBackend for DemoDevices {
    fn captures(&self) -> Vec<Endpoint> {
        self.inner.lock().unwrap().captures.clone()
    }
    fn renders(&self) -> Vec<Endpoint> {
        self.inner.lock().unwrap().renders.clone()
    }
    fn default_capture(&self) -> Option<String> {
        Some(self.inner.lock().unwrap().default_capture.clone())
    }
    fn default_render(&self) -> Option<String> {
        Some(self.inner.lock().unwrap().default_render.clone())
    }
    fn set_default(&self, id: &str) -> anyhow::Result<()> {
        let mut g = self.inner.lock().unwrap();
        if g.captures.iter().any(|e| e.id == id) {
            g.default_capture = id.into();
        } else if g.renders.iter().any(|e| e.id == id) {
            g.default_render = id.into();
        } else {
            anyhow::bail!("no device {id}");
        }
        Ok(())
    }
    fn volume(&self, id: &str) -> anyhow::Result<(f32, bool)> {
        Ok(*self
            .inner
            .lock()
            .unwrap()
            .volumes
            .get(id)
            .unwrap_or(&(0.8, false)))
    }
    fn set_volume(&self, id: &str, level: f32) -> anyhow::Result<()> {
        let mut g = self.inner.lock().unwrap();
        let e = g.volumes.entry(id.into()).or_insert((0.8, false));
        e.0 = level.clamp(0.0, 1.0);
        Ok(())
    }
    fn set_mute(&self, id: &str, muted: bool) -> anyhow::Result<()> {
        let mut g = self.inner.lock().unwrap();
        g.volumes.entry(id.into()).or_insert((0.8, false)).1 = muted;
        Ok(())
    }
    fn peaks(&self, ids: &[String]) -> Vec<(String, f32)> {
        ids.iter().map(|i| (i.clone(), 0.0)).collect()
    }
}

/// The backend for this platform.
pub fn backend(demo: bool) -> Box<dyn DeviceBackend> {
    #[cfg(windows)]
    if !demo {
        return Box::new(WindowsDevices);
    }
    let _ = demo;
    Box::new(DemoDevices::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_the_hardware_part() {
        assert_eq!(
            display_name("Microphone (Shure MV7)", DeviceKind::Mic),
            "Shure MV7"
        );
        assert_eq!(
            display_name("Speakers (Realtek(R) Audio)", DeviceKind::Speakers),
            "Realtek(R) Audio"
        );
        assert_eq!(display_name("Studio Mic", DeviceKind::Mic), "Studio Mic");
        assert_eq!(
            display_name("CABLE Output (VB-Audio Virtual Cable)", DeviceKind::Resona),
            "Resona (cleaned voice)"
        );
    }

    #[test]
    fn resona_first_and_cable_input_never_a_speaker() {
        let d = DemoDevices::default();
        let s = state(&d, None);
        assert_eq!(s.inputs[0].kind, DeviceKind::Resona);
        assert_eq!(s.inputs.len(), 4);
        assert!(s.outputs.iter().all(|o| o.id != "cable-in"));
        assert_eq!(s.outputs.len(), 2);
        assert!(s.inputs.iter().any(|i| i.kind == DeviceKind::Headset));
        assert!(s.outputs.iter().any(|o| o.kind == DeviceKind::Headphones));
        assert_eq!(s.inputs.iter().filter(|i| i.is_default).count(), 1);
    }

    #[test]
    fn switching_moves_the_default_and_the_volume_follows_the_real_mic() {
        let d = DemoDevices::default();
        d.set_default("cable-out").unwrap();
        // Default is Resona's output: the volume shown is the mic Resona listens to.
        let s = state(&d, Some("mic-headset"));
        assert!(
            s.inputs
                .iter()
                .find(|i| i.id == "cable-out")
                .unwrap()
                .is_default
        );
        assert_eq!(s.input_volume.as_ref().unwrap().device_id, "mic-headset");
        d.set_default("mic-laptop").unwrap();
        d.set_volume("mic-laptop", 0.4).unwrap();
        let s = state(&d, Some("mic-headset"));
        let v = s.input_volume.unwrap();
        assert_eq!(v.device_id, "mic-laptop");
        assert!((v.level - 0.4).abs() < 1e-6);
        d.set_default("spk-headset").unwrap();
        d.set_mute("spk-headset", true).unwrap();
        let s = state(&d, None);
        assert_eq!(s.output_volume.as_ref().unwrap().device_id, "spk-headset");
        assert!(s.output_volume.unwrap().muted);
        assert!(d.set_default("nope").is_err());
    }
}
