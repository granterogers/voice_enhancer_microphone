//! The tray device picker: switch the Windows default microphone / speakers, and read or set an
//! endpoint's volume, mute and peak level.
//!
//! Windows has no public API for changing the default device. Like the Sound control panel (and
//! every device switcher), this uses the undocumented `IPolicyConfig` interface of
//! `CPolicyConfigClient`. The interface declaration and the "set all three roles" approach are
//! adapted from fluent-sound-switcher (`src-tauri/src/audio/policy.rs`), MIT License,
//! Copyright (c) 2026 Gabriel Leocadio — see `THIRD_PARTY_NOTICES.md`.

use super::com::ComGuard;
use super::devices::{device_by_id, device_id, enumerator};
use core::ffi::c_void;
use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// `CPolicyConfigClient`.
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// `set_default_endpoint`, `set_property_value` and `set_endpoint_visibility` are called; the
/// others are declared so every vtable slot is right.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self, id: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    unsafe fn get_device_format(
        &self,
        id: PCWSTR,
        default: i32,
        format: *mut *mut c_void,
    ) -> HRESULT;
    unsafe fn reset_device_format(&self, id: PCWSTR) -> HRESULT;
    unsafe fn set_device_format(
        &self,
        id: PCWSTR,
        endpoint: *mut c_void,
        mix: *mut c_void,
    ) -> HRESULT;
    unsafe fn get_processing_period(
        &self,
        id: PCWSTR,
        default: i32,
        default_period: *mut i64,
        min_period: *mut i64,
    ) -> HRESULT;
    unsafe fn set_processing_period(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn get_share_mode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn set_share_mode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn get_property_value(
        &self,
        id: PCWSTR,
        fx_store: i32,
        key: *const PROPERTYKEY,
        value: *mut c_void,
    ) -> HRESULT;
    unsafe fn set_property_value(
        &self,
        id: PCWSTR,
        fx_store: i32,
        key: *const PROPERTYKEY,
        value: *mut c_void,
    ) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    unsafe fn set_endpoint_visibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

fn policy_config() -> windows_core::Result<IPolicyConfig> {
    unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) }
}

/// Set an endpoint property the way the Sound control panel does (e.g. its name).
pub(crate) fn policy_set_property(
    id: &str,
    key: &PROPERTYKEY,
    value: &mut windows::Win32::System::Com::StructuredStorage::PROPVARIANT,
) -> windows_core::Result<()> {
    let w = HSTRING::from(id);
    let cfg = policy_config()?;
    unsafe {
        cfg.set_property_value(PCWSTR(w.as_ptr()), 0, key, value as *mut _ as *mut c_void)
            .ok()
    }
}

/// Turn an endpoint on or off (the Sound control panel's Enable / Disable).
pub(crate) fn policy_set_visibility(id: &str, on: bool) -> windows_core::Result<()> {
    let w = HSTRING::from(id);
    let cfg = policy_config()?;
    unsafe {
        cfg.set_endpoint_visibility(PCWSTR(w.as_ptr()), on as i32)
            .ok()
    }
}

/// Make `id` the Windows default device for every role (console, multimedia and
/// communications), so apps set to "Default" and to "Default communications" both follow it.
pub fn set_default_device(id: &str) -> anyhow::Result<()> {
    let _com = ComGuard::mta()?;
    // Fails early (and clearly) for an unplugged or disabled device.
    device_by_id(id)?;
    let cfg = policy_config()?;
    let w = HSTRING::from(id);
    for role in [eConsole, eMultimedia, eCommunications] {
        unsafe { cfg.set_default_endpoint(PCWSTR(w.as_ptr()), role).ok()? };
    }
    Ok(())
}

fn default_id(flow: EDataFlow) -> Option<String> {
    let _com = ComGuard::mta().ok()?;
    let e = enumerator().ok()?;
    let d = unsafe { e.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
    device_id(&d).ok()
}

/// The Windows default microphone (console role), if any.
pub fn default_capture_id() -> Option<String> {
    default_id(eCapture)
}

/// The Windows default playback device (console role), if any.
pub fn default_render_id() -> Option<String> {
    default_id(eRender)
}

fn endpoint_volume(id: &str) -> anyhow::Result<IAudioEndpointVolume> {
    let d = device_by_id(id)?;
    Ok(unsafe { d.Activate(CLSCTX_ALL, None)? })
}

/// Master volume (0..1) and mute of an endpoint.
pub fn device_volume(id: &str) -> anyhow::Result<(f32, bool)> {
    let _com = ComGuard::mta()?;
    let v = endpoint_volume(id)?;
    unsafe { Ok((v.GetMasterVolumeLevelScalar()?, v.GetMute()?.as_bool())) }
}

pub fn set_device_volume(id: &str, level: f32) -> anyhow::Result<()> {
    let _com = ComGuard::mta()?;
    let v = endpoint_volume(id)?;
    unsafe { v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())? };
    Ok(())
}

pub fn set_device_mute(id: &str, muted: bool) -> anyhow::Result<()> {
    let _com = ComGuard::mta()?;
    let v = endpoint_volume(id)?;
    unsafe { v.SetMute(muted, std::ptr::null())? };
    Ok(())
}

/// Peak level (0..1) of each endpoint since the last call. Windows only meters a device while
/// some app has a stream open on it, so an idle microphone reads 0.
pub fn device_peaks(ids: &[String]) -> Vec<(String, f32)> {
    let Ok(_com) = ComGuard::mta() else {
        return Vec::new();
    };
    ids.iter()
        .map(|id| {
            let p = device_by_id(id)
                .and_then(|d| {
                    Ok(unsafe { d.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)? })
                })
                .and_then(|m| Ok(unsafe { m.GetPeakValue()? }))
                .unwrap_or(0.0);
            (id.clone(), p)
        })
        .collect()
}
