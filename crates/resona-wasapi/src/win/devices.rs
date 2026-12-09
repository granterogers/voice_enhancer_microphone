//! Endpoint enumeration and lookup.

use crate::apps::is_vb_cable_render;
use crate::Endpoint;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eRender, EDataFlow, Headphones, Headset, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, PKEY_AudioEndpoint_FormFactor, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt32;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

pub(crate) fn enumerator() -> anyhow::Result<IMMDeviceEnumerator> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

pub(crate) fn device_id(dev: &IMMDevice) -> anyhow::Result<String> {
    unsafe {
        let p: PWSTR = dev.GetId()?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s?)
    }
}

pub(crate) fn friendly_name(dev: &IMMDevice) -> anyhow::Result<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ)?;
        let v = store.GetValue(&PKEY_Device_FriendlyName)?;
        Ok(v.to_string())
    }
}

fn is_headphones(dev: &IMMDevice) -> bool {
    unsafe {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return false;
        };
        let Ok(v) = store.GetValue(&PKEY_AudioEndpoint_FormFactor) else {
            return false;
        };
        match PropVariantToUInt32(&v) {
            Ok(f) => f as i32 == Headphones.0 || f as i32 == Headset.0,
            Err(_) => false,
        }
    }
}

fn list(flow: EDataFlow) -> anyhow::Result<Vec<Endpoint>> {
    // Public entry point: callable from any thread, so make sure COM is initialised here.
    let _com = super::com::ComGuard::mta()?;
    let e = enumerator()?;
    let default_id = unsafe { e.GetDefaultAudioEndpoint(flow, eCommunications) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let coll = unsafe { e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)? };
    let n = unsafe { coll.GetCount()? };
    let mut v = Vec::with_capacity(n as usize);
    for i in 0..n {
        let d = unsafe { coll.Item(i)? };
        let id = device_id(&d)?;
        v.push(Endpoint {
            name: friendly_name(&d).unwrap_or_else(|_| id.clone()),
            is_default: default_id.as_deref() == Some(id.as_str()),
            is_headphones: is_headphones(&d),
            id,
        });
    }
    Ok(v)
}

/// Active microphones.
pub fn capture_endpoints() -> anyhow::Result<Vec<Endpoint>> {
    list(eCapture)
}

/// Active render endpoints (for the monitor and the virtual-mic picker).
pub fn render_endpoints() -> anyhow::Result<Vec<Endpoint>> {
    list(eRender)
}

/// VB-CABLE's "CABLE Input" render endpoint, if installed.
pub fn vb_cable_render() -> anyhow::Result<Option<Endpoint>> {
    Ok(render_endpoints()?
        .into_iter()
        .find(|e| is_vb_cable_render(&e.name)))
}

pub(crate) fn vb_cable_render_device() -> anyhow::Result<Option<IMMDevice>> {
    match vb_cable_render()? {
        Some(ep) => Ok(Some(device_by_id(&ep.id)?)),
        None => Ok(None),
    }
}

/// The capture side of VB-CABLE (what call apps record from).
pub(crate) fn vb_cable_capture_device() -> anyhow::Result<Option<IMMDevice>> {
    for ep in capture_endpoints()? {
        if crate::apps::is_vb_cable_capture(&ep.name) {
            return Ok(Some(device_by_id(&ep.id)?));
        }
    }
    Ok(None)
}

pub(crate) fn device_by_id(id: &str) -> anyhow::Result<IMMDevice> {
    let e = enumerator()?;
    let d = unsafe { e.GetDevice(&HSTRING::from(id))? };
    let state = unsafe { d.GetState()? };
    anyhow::ensure!(state == DEVICE_STATE_ACTIVE, "device {id} is not active");
    Ok(d)
}

/// Default communications microphone, falling back to the default console one. Never VB-CABLE's
/// own output (that would feed our output back into our input).
pub(crate) fn default_capture_device() -> anyhow::Result<IMMDevice> {
    let e = enumerator()?;
    for role in [eCommunications, eConsole] {
        if let Ok(d) = unsafe { e.GetDefaultAudioEndpoint(eCapture, role) } {
            let name = friendly_name(&d).unwrap_or_default();
            if !crate::apps::is_vb_cable_capture(&name) {
                return Ok(d);
            }
        }
    }
    // Any active mic that isn't the cable.
    for ep in capture_endpoints()? {
        if !crate::apps::is_vb_cable_capture(&ep.name) {
            return device_by_id(&ep.id);
        }
    }
    anyhow::bail!("no microphone found")
}

/// Default playback device for monitoring ("Hear yourself"). Never VB-CABLE: that would send the
/// monitor into the call.
pub(crate) fn default_monitor_device() -> anyhow::Result<IMMDevice> {
    let e = enumerator()?;
    for role in [eConsole, eCommunications] {
        if let Ok(d) = unsafe { e.GetDefaultAudioEndpoint(eRender, role) } {
            let name = friendly_name(&d).unwrap_or_default();
            if !is_vb_cable_render(&name) {
                return Ok(d);
            }
        }
    }
    for ep in render_endpoints()? {
        if !is_vb_cable_render(&ep.name) {
            return device_by_id(&ep.id);
        }
    }
    anyhow::bail!("no playback device other than VB-CABLE")
}
