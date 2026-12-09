//! Monitor / playback output: renders a mono 48 kHz sample stream to the default playback device
//! (never VB-CABLE). Used for "Hear yourself" and live monitoring. Runs on its own thread with
//! MMCSS; the loop doesn't allocate.

use super::com::ComGuard;
use super::devices::{default_monitor_device, friendly_name};
use super::stream::{Flow, Stream};
use super::thread::ProAudio;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::WaitForSingleObject;

/// Render `src` (mono, 48 kHz) until `stop` is set. Calls `on_open` with the device name (or the
/// error) once the stream is running. Missing samples play as silence.
pub fn run_player(
    mut src: rtrb::Consumer<f32>,
    stop: &AtomicBool,
    on_open: impl FnOnce(anyhow::Result<String>),
) -> anyhow::Result<()> {
    let _com = ComGuard::mta()?;
    let opened = (|| -> anyhow::Result<(Stream, String)> {
        let dev = default_monitor_device()?;
        let name = friendly_name(&dev).unwrap_or_default();
        let mut s = Stream::open_converted(&dev, Flow::Render, 48_000, 2)?;
        s.prefill_silence()?;
        s.start()?;
        Ok((s, name))
    })();
    let (mut stream, name) = match opened {
        Ok(v) => v,
        Err(e) => {
            on_open(Err(anyhow::anyhow!("{e:#}")));
            return Err(e);
        }
    };
    on_open(Ok(name));
    let _mmcss = ProAudio::enter();
    let mut scratch = vec![0.0f32; stream.max_samples().max(4096)];
    while !stop.load(Ordering::Acquire) {
        let w = unsafe { WaitForSingleObject(stream.event(), 100) };
        if w != WAIT_OBJECT_0 {
            continue;
        }
        let r = stream.fill_render(&mut scratch, |buf| {
            for frame in buf.chunks_mut(2) {
                let v = src.pop().unwrap_or(0.0);
                frame.iter_mut().for_each(|x| *x = v);
            }
        });
        if r.is_err() {
            break; // device gone; the host can reopen
        }
    }
    let _ = stream.stop();
    Ok(())
}
