//! Monitor / playback output: renders a mono 48 kHz sample stream to the default playback device
//! (never VB-CABLE). Used for "Hear yourself" and live monitoring. Runs on its own thread with
//! MMCSS; the render loop doesn't allocate.
//!
//! It follows Windows: when the default playback device changes (headphones plugged in, a new
//! choice in Sound settings or Resona's device list) or the device disappears, it closes the
//! stream and opens the new default. Before 1.3.1 it stopped for good on the first device error,
//! and live listening stayed silent until Resona restarted.

use super::com::ComGuard;
use super::devices::{default_monitor_device, device_id, friendly_name};
use super::notify::DeviceWatcher;
use super::stream::{Flow, Stream};
use super::thread::ProAudio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::WaitForSingleObject;

/// How often to retry while no playback device can be opened.
const RETRY: Duration = Duration::from_millis(500);

/// Render `src` (mono, 48 kHz) until `stop` is set. Calls `on_open` with the device name (or the
/// error) each time a stream opens (or fails to). Missing samples play as silence; while no
/// device is open, incoming samples are dropped so nothing piles up.
pub fn run_player(
    mut src: rtrb::Consumer<f32>,
    stop: &AtomicBool,
    mut on_open: impl FnMut(anyhow::Result<String>),
) -> anyhow::Result<()> {
    let _com = ComGuard::mta()?;
    let changed = Arc::new(AtomicBool::new(false));
    let _watch = DeviceWatcher::register_playback(changed.clone())
        .map_err(|e| log::warn!("playback device notifications unavailable: {e:#}"))
        .ok();
    let _mmcss = ProAudio::enter();
    while !stop.load(Ordering::Acquire) {
        changed.store(false, Ordering::Release);
        let opened = (|| -> anyhow::Result<(Stream, String, String)> {
            let dev = default_monitor_device()?;
            let id = device_id(&dev)?;
            let name = friendly_name(&dev).unwrap_or_default();
            let mut s = Stream::open_converted(&dev, Flow::Render, 48_000, 2)?;
            s.prefill_silence()?;
            s.start()?;
            Ok((s, id, name))
        })();
        let (mut stream, id, name) = match opened {
            Ok(v) => v,
            Err(e) => {
                on_open(Err(anyhow::anyhow!("{e:#}")));
                let until = Instant::now() + RETRY;
                while Instant::now() < until && !stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(20));
                    drain(&mut src);
                }
                continue;
            }
        };
        on_open(Ok(name));
        let mut scratch = vec![0.0f32; stream.max_samples().max(4096)];
        while !stop.load(Ordering::Acquire) {
            if changed.swap(false, Ordering::AcqRel) && default_changed(&id) {
                break; // a new default playback device: reopen there
            }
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
                break; // device gone or invalidated: reopen
            }
        }
        let _ = stream.stop();
    }
    Ok(())
}

/// True if the default playback device is no longer `id` (or can't be read).
fn default_changed(id: &str) -> bool {
    match default_monitor_device().and_then(|d| device_id(&d)) {
        Ok(now) => now != id,
        Err(_) => true,
    }
}

fn drain(src: &mut rtrb::Consumer<f32>) {
    let n = src.slots();
    if let Ok(c) = src.read_chunk(n) {
        c.commit_all();
    }
}
