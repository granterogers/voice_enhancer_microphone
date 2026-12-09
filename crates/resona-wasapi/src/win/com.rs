//! COM apartment guard.

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Joins the multithreaded apartment for the life of the guard (WASAPI objects are free-threaded
/// in the MTA, which is what lets the control thread build streams the audio thread then uses).
pub struct ComGuard {
    owns: bool,
}

impl ComGuard {
    pub fn mta() -> anyhow::Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK / S_FALSE: initialised (S_FALSE = already, still needs a matching uninit).
        if hr.is_ok() {
            Ok(Self { owns: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // The thread is already in a single-threaded apartment (e.g. a UI thread): COM is
            // usable as is, and this guard must not uninitialise it.
            Ok(Self { owns: false })
        } else {
            anyhow::bail!("CoInitializeEx(MTA) failed: {hr:?}")
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owns {
            unsafe { CoUninitialize() };
        }
    }
}
