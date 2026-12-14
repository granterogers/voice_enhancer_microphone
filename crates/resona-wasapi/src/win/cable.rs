//! Tidy VB-CABLE so it looks like part of Resona: its microphone ("CABLE Output") is renamed
//! "Resona Microphone", its playback side ("CABLE Input", which Resona sends the cleaned voice
//! to) "Resona Internal", and the extra "CABLE In 16ch" playback device it adds since 2024 is
//! turned off. Windows shows the driver's name in brackets after the device name ("Resona
//! Microphone (VB-Audio Virtual Cable)"); that part can't be changed without our own driver.
//!
//! Renaming and turning off are what the Sound control panel does (Properties → name, Disable),
//! through the same undocumented `IPolicyConfig` as the default-device switch, with the endpoint
//! property store as a fallback. [`restore_vb_cable`] puts everything back.

use super::com::ComGuard;
use super::devices::{device_id, enumerator};
use super::policy::{policy_set_property, policy_set_visibility};
use windows::core::HSTRING;
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    eAll, eCapture, eRender, EDataFlow, IMMDevice, IMMEndpoint, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    DEVICE_STATE_DISABLED,
};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantChangeType, PROPVARIANT, PVCHF_DEFAULT,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Com::{STGM_READ, STGM_READWRITE};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows_core::Interface;

use crate::apps::CABLE_EXTRA_NAME;
pub use crate::apps::{CABLE_LINK_NAME, CABLE_MIC_NAME};

/// VB-CABLE's driver ("adapter") name: the part Windows shows in brackets.
const ADAPTER: &str = "vb-audio virtual cable";
/// VB-CABLE's own names for its endpoints.
const ORIG_MIC: &str = "CABLE Output";
const ORIG_LINK: &str = "CABLE Input";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Mic,
    Link,
    Extra,
}

struct CableEndpoint {
    id: String,
    role: Role,
    desc: String,
    /// The full name apps show ("Resona Microphone (VB-Audio Virtual Cable)").
    full: String,
    enabled: bool,
}

/// What [`cable_state`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CableState {
    /// VB-CABLE's microphone and playback side are both there.
    pub installed: bool,
    /// Renamed for Resona, and the extra 16-channel device is off.
    pub tidy: bool,
}

/// Result of a tidy or restore.
#[derive(Debug, PartialEq, Eq)]
pub enum TidyOutcome {
    Done,
    /// Windows refused the change for a standard user: run it again with admin rights.
    NeedsAdmin,
    /// VB-CABLE isn't installed (or Windows hasn't finished adding it yet).
    NotInstalled,
}

fn role_of(flow: EDataFlow, desc: &str) -> Option<Role> {
    let d = desc.trim();
    let is = |a: &str| d.eq_ignore_ascii_case(a);
    if flow == eCapture && (is(ORIG_MIC) || is(CABLE_MIC_NAME)) {
        Some(Role::Mic)
    } else if flow == eRender && (is(ORIG_LINK) || is(CABLE_LINK_NAME)) {
        Some(Role::Link)
    } else if flow == eRender
        && (is(CABLE_EXTRA_NAME) || d.to_ascii_lowercase().starts_with("cable in 16"))
    {
        Some(Role::Extra)
    } else {
        None
    }
}

fn string_prop(dev: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let v = store.GetValue(key).ok()?;
        let s = v.to_string();
        (!s.is_empty()).then_some(s)
    }
}

fn flow_of(dev: &IMMDevice) -> Option<EDataFlow> {
    let ep: IMMEndpoint = dev.cast().ok()?;
    unsafe { ep.GetDataFlow().ok() }
}

/// VB-CABLE's endpoints, on or off. Unplugged leftovers of older installs are ignored.
fn cable_endpoints() -> anyhow::Result<Vec<CableEndpoint>> {
    let e = enumerator()?;
    let mask = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0);
    let coll = unsafe { e.EnumAudioEndpoints(eAll, mask)? };
    let n = unsafe { coll.GetCount()? };
    let mut v = Vec::new();
    for i in 0..n {
        let d = unsafe { coll.Item(i)? };
        // The driver's name, or failing that the full name "Name (driver)".
        let adapter = string_prop(&d, &PKEY_DeviceInterface_FriendlyName)
            .or_else(|| string_prop(&d, &PKEY_Device_FriendlyName))
            .unwrap_or_default();
        if !adapter.to_ascii_lowercase().contains(ADAPTER) {
            continue;
        }
        let (Some(flow), Some(desc)) = (flow_of(&d), string_prop(&d, &PKEY_Device_DeviceDesc))
        else {
            continue;
        };
        let Some(role) = role_of(flow, &desc) else {
            continue;
        };
        let state = unsafe { d.GetState()? };
        v.push(CableEndpoint {
            id: device_id(&d)?,
            role,
            full: string_prop(&d, &PKEY_Device_FriendlyName).unwrap_or_default(),
            desc,
            enabled: state == DEVICE_STATE_ACTIVE,
        });
    }
    Ok(v)
}

fn state_of(eps: &[CableEndpoint]) -> CableState {
    let has = |r: Role| eps.iter().any(|e| e.role == r && e.enabled);
    let named = |r: Role, name: &str| {
        eps.iter()
            .filter(|e| e.role == r)
            .all(|e| e.desc.eq_ignore_ascii_case(name))
    };
    let installed = has(Role::Mic) && has(Role::Link);
    CableState {
        installed,
        tidy: installed
            && named(Role::Mic, CABLE_MIC_NAME)
            && named(Role::Link, CABLE_LINK_NAME)
            && !has(Role::Extra),
    }
}

/// Is VB-CABLE installed, and already tidied for Resona?
pub fn cable_state() -> anyhow::Result<CableState> {
    let _com = ComGuard::mta()?;
    Ok(state_of(&cable_endpoints()?))
}

/// One line per VB-CABLE endpoint, as apps see it through Windows' audio API:
/// `<microphone|playback>\t<name>\t<full name>\t<on|off>`.
pub fn cable_report() -> anyhow::Result<Vec<String>> {
    let _com = ComGuard::mta()?;
    Ok(cable_endpoints()?
        .iter()
        .map(|e| {
            format!(
                "{}\t{}\t{}\t{}",
                if e.role == Role::Mic {
                    "microphone"
                } else {
                    "playback"
                },
                e.desc,
                e.full,
                if e.enabled { "on" } else { "off" }
            )
        })
        .collect())
}

/// A `VT_LPWSTR` string, the type Windows keeps device names in. (`PROPVARIANT::from(&str)` makes a
/// `VT_BSTR`, which Windows stores as an opaque blob: the name then reads back fine through the
/// property store, but Windows can't build the full name apps show from it, which comes out empty.)
fn lpwstr(value: &str) -> windows_core::Result<PROPVARIANT> {
    let src = PROPVARIANT::from(value);
    let mut dst = PROPVARIANT::default();
    unsafe { PropVariantChangeType(&mut dst, &src, PVCHF_DEFAULT, VT_LPWSTR)? };
    if dst.vt() != VT_LPWSTR {
        return Err(windows_core::Error::new(
            windows::Win32::Foundation::E_UNEXPECTED,
            "couldn't make a VT_LPWSTR name",
        ));
    }
    Ok(dst)
}

fn mm_enumerator() -> windows_core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn is_denied(e: &windows_core::Error) -> bool {
    e.code() == E_ACCESSDENIED
}

/// Set a string property on an endpoint: through `IPolicyConfig` (what the Sound panel uses),
/// else the property store, which needs admin rights.
fn set_string(id: &str, key: &PROPERTYKEY, value: &str) -> windows_core::Result<()> {
    let w = HSTRING::from(id);
    let mut pv = lpwstr(value)?;
    if policy_set_property(id, key, &mut pv).is_ok() {
        return Ok(());
    }
    unsafe {
        let d = mm_enumerator()?.GetDevice(&w)?;
        let store = d.OpenPropertyStore(STGM_READWRITE)?;
        store.SetValue(key, &pv)?;
        store.Commit()
    }
}

/// Give an endpoint a new name. Windows normally rebuilds the full name ("Name (Adapter)") from
/// the description; if it didn't, set that too so every app sees the new name.
fn rename(id: &str, name: &str) -> windows_core::Result<()> {
    set_string(id, &PKEY_Device_DeviceDesc, name)?;
    let d = unsafe { mm_enumerator()?.GetDevice(&HSTRING::from(id))? };
    let full = string_prop(&d, &PKEY_Device_FriendlyName).unwrap_or_default();
    if !full.starts_with(name) {
        let adapter = string_prop(&d, &PKEY_DeviceInterface_FriendlyName)
            .unwrap_or_else(|| "VB-Audio Virtual Cable".into());
        set_string(
            id,
            &PKEY_Device_FriendlyName,
            &format!("{name} ({adapter})"),
        )?;
    }
    Ok(())
}

fn set_enabled(id: &str, on: bool) -> windows_core::Result<()> {
    policy_set_visibility(id, on)
}

fn apply(tidy: bool) -> anyhow::Result<TidyOutcome> {
    let _com = ComGuard::mta()?;
    let eps = cable_endpoints()?;
    if !eps.iter().any(|e| e.role != Role::Extra) {
        return Ok(TidyOutcome::NotInstalled);
    }
    let mut denied = false;
    let mut first_err: Option<anyhow::Error> = None;
    let mut run = |what: &str, r: windows_core::Result<()>| {
        if let Err(e) = r {
            if is_denied(&e) {
                denied = true;
            } else if first_err.is_none() {
                first_err = Some(anyhow::anyhow!("{what}: {e}"));
            }
        }
    };
    for ep in &eps {
        let target = match (ep.role, tidy) {
            (Role::Mic, true) => Some(CABLE_MIC_NAME),
            (Role::Link, true) => Some(CABLE_LINK_NAME),
            (Role::Mic, false) => Some(ORIG_MIC),
            (Role::Link, false) => Some(ORIG_LINK),
            (Role::Extra, _) => None,
        };
        match target {
            Some(name) if !ep.desc.eq_ignore_ascii_case(name) => {
                run(&format!("renaming {}", ep.desc), rename(&ep.id, name))
            }
            Some(_) => {}
            None if ep.enabled == tidy => run(
                &format!("turning {} {}", ep.desc, if tidy { "off" } else { "on" }),
                set_enabled(&ep.id, !tidy),
            ),
            None => {}
        }
    }
    if denied {
        return Ok(TidyOutcome::NeedsAdmin);
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    let after_eps = cable_endpoints()?;
    let after = state_of(&after_eps);
    anyhow::ensure!(
        after.tidy == tidy || !after.installed,
        "Windows accepted the change but the device names didn't change"
    );
    // What apps show is the full name ("Resona Microphone (VB-Audio Virtual Cable)"): make sure
    // Windows rebuilt it from the new name.
    if let Some(e) = after_eps
        .iter()
        .find(|e| e.role != Role::Extra && !e.full.starts_with(e.desc.as_str()))
    {
        anyhow::bail!(
            "Windows shows {:?} as {:?}: the full name didn't follow",
            e.desc,
            e.full
        );
    }
    Ok(TidyOutcome::Done)
}

/// Rename VB-CABLE for Resona and turn its extra 16-channel playback device off.
pub fn tidy_vb_cable() -> anyhow::Result<TidyOutcome> {
    apply(true)
}

/// Put VB-CABLE's own names back and turn the 16-channel device on again.
pub fn restore_vb_cable() -> anyhow::Result<TidyOutcome> {
    apply(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(role: Role, desc: &str, enabled: bool) -> CableEndpoint {
        CableEndpoint {
            id: desc.into(),
            role,
            desc: desc.into(),
            full: String::new(),
            enabled,
        }
    }

    #[test]
    fn roles() {
        assert_eq!(role_of(eCapture, "CABLE Output"), Some(Role::Mic));
        assert_eq!(role_of(eCapture, "Resona Microphone"), Some(Role::Mic));
        assert_eq!(role_of(eRender, "CABLE Input"), Some(Role::Link));
        assert_eq!(role_of(eRender, "Resona Internal"), Some(Role::Link));
        assert_eq!(role_of(eRender, "CABLE In 16 Ch"), Some(Role::Extra));
        // What Windows actually shows (the .inf says "16 Ch").
        assert_eq!(role_of(eRender, "CABLE In 16ch"), Some(Role::Extra));
        assert_eq!(role_of(eRender, "CABLE Output"), None);
        assert_eq!(role_of(eCapture, "Microphone"), None);
    }

    #[test]
    fn state() {
        let fresh = [
            ep(Role::Mic, "CABLE Output", true),
            ep(Role::Link, "CABLE Input", true),
            ep(Role::Extra, "CABLE In 16 Ch", true),
        ];
        assert_eq!(
            state_of(&fresh),
            CableState {
                installed: true,
                tidy: false
            }
        );
        let tidy = [
            ep(Role::Mic, CABLE_MIC_NAME, true),
            ep(Role::Link, CABLE_LINK_NAME, true),
            ep(Role::Extra, "CABLE In 16 Ch", false),
        ];
        assert!(state_of(&tidy).tidy);
        assert_eq!(state_of(&[]), CableState::default());
    }
}
