//! IMMNotificationClient: device add/remove/state/default changes → a flag + a wake-up event for
//! the control thread (never touches the audio thread directly).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::{HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eRender, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, DEVICE_STATE,
};
use windows::Win32::System::Threading::SetEvent;

#[implement(IMMNotificationClient)]
struct Client {
    changed: Arc<AtomicBool>,
    preferred: Option<String>,
    /// Also report a change of the default playback device (the monitor follows it).
    follow_render: bool,
    wake: usize, // HANDLE value (HANDLE isn't Send/Sync); 0 = none
}

impl Client {
    fn flag(&self) {
        self.changed.store(true, Ordering::Release);
        if self.wake != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(self.wake as *mut core::ffi::c_void));
            }
        }
    }
    fn concerns_us(&self, id: &PCWSTR) -> bool {
        // Any capture-side change may matter (our device, or the default we follow); render
        // changes matter for VB-CABLE. Cheap to over-report: the control thread re-checks.
        let _ = id;
        true
    }
}

impl IMMNotificationClient_Impl for Client_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        if self.concerns_us(id) {
            self.flag();
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, id: &PCWSTR) -> windows::core::Result<()> {
        // The remembered device coming back is a reason to switch back to it.
        if self.preferred.is_some() && self.concerns_us(id) {
            self.flag();
        }
        Ok(())
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        if self.concerns_us(id) {
            self.flag();
        }
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        // We follow the default communications mic unless the user pinned one.
        if self.preferred.is_none() && flow == eCapture && role == eCommunications {
            self.flag();
        }
        if self.follow_render && flow == eRender {
            let _ = role;
            self.flag();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Keeps the callback registered until dropped.
pub struct DeviceWatcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl DeviceWatcher {
    pub fn register(
        changed: Arc<AtomicBool>,
        preferred: Option<String>,
        wake: HANDLE,
    ) -> anyhow::Result<Self> {
        Self::new(Client {
            changed,
            preferred,
            follow_render: false,
            wake: wake.0 as usize,
        })
    }

    /// For the monitor: flags any device change, including a new default playback device.
    pub fn register_playback(changed: Arc<AtomicBool>) -> anyhow::Result<Self> {
        Self::new(Client {
            changed,
            preferred: None,
            follow_render: true,
            wake: 0,
        })
    }

    fn new(client: Client) -> anyhow::Result<Self> {
        let enumerator = super::devices::enumerator()?;
        let client: IMMNotificationClient = client.into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        Ok(Self { enumerator, client })
    }
}

impl Drop for DeviceWatcher {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}
