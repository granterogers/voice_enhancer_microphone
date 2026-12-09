//! "Live in": which apps are recording from VB-CABLE's output right now.

use crate::apps::friendly_app_name;
use crate::LiveSession;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

fn process_image(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Sessions on the VB-CABLE capture endpoint (empty if VB-CABLE isn't installed). Our own
/// process is excluded. Call off the audio thread (it allocates and makes COM calls).
pub fn live_sessions() -> anyhow::Result<Vec<LiveSession>> {
    let Some(dev) = super::devices::vb_cable_capture_device()? else {
        return Ok(Vec::new());
    };
    let me = std::process::id();
    let mut out: Vec<LiveSession> = Vec::new();
    unsafe {
        let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
        let en = mgr.GetSessionEnumerator()?;
        for i in 0..en.GetCount()? {
            let ctl = en.GetSession(i)?;
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if pid == 0 || pid == me {
                continue;
            }
            let active = ctl
                .GetState()
                .map(|s| s == AudioSessionStateActive)
                .unwrap_or(false);
            let app = process_image(pid)
                .map(|p| friendly_app_name(&p))
                .unwrap_or_else(|| format!("PID {pid}"));
            match out.iter_mut().find(|s| s.app == app) {
                Some(s) => s.active |= active,
                None => out.push(LiveSession { pid, app, active }),
            }
        }
    }
    out.sort_by(|a, b| b.active.cmp(&a.active).then(a.app.cmp(&b.app)));
    Ok(out)
}
