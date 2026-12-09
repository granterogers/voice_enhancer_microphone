//! Audio-thread priority: MMCSS "Pro Audio" and an EcoQoS / power-throttling opt-out.

use windows::core::w;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThread,
    SetThreadInformation, ThreadPowerThrottling, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
};

/// Registered with MMCSS for the guard's lifetime.
pub struct ProAudio {
    task: Option<HANDLE>,
}

impl ProAudio {
    pub fn enter() -> Self {
        let mut idx = 0u32;
        let task = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx) }.ok();
        if task.is_none() {
            log::warn!("MMCSS \"Pro Audio\" registration failed; running at normal priority");
        }
        // Opt out of EcoQoS: ControlMask = execution speed, StateMask = 0 → never throttle.
        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let r = unsafe {
            SetThreadInformation(
                GetCurrentThread(),
                ThreadPowerThrottling,
                &state as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
            )
        };
        if let Err(e) = r {
            log::warn!("power-throttling opt-out failed: {e}");
        }
        Self { task }
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(t);
            }
        }
    }
}
