//! The audio host: owns the engine, runs the backend on a dedicated audio thread, and serves the
//! UI (status, meters, calibration, record/playback, monitor). Everything here runs on non-audio
//! threads; the audio thread only ever sees the engine wrapped in a [`Tapped`].

use crate::callsim::{CallSim, ListenAs};
use crate::meters::{MeterAggregator, UiMeters};
use crate::tap::Tapped;
use crate::voiceprints::VoiceStore;
use resona_engine::voicecheck::{self, VoiceReport};
use resona_engine::voiceid::Enrolled;
use resona_engine::{
    AudioBackend, CalibrationPhase, Controller, DenoiserKind, Engine, EngineParams, LatencyReport,
    MeterFrame, MlMode, SimpleControls,
};
use resona_wasapi::{Endpoint, LiveSession};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RECORD_SECONDS: usize = 10;
/// Pure digital zeros for this long means the mic is blocked or muted (a real mic has noise).
const MIC_SILENT_AFTER: Duration = Duration::from_secs(3);
const RECORD_SAMPLES: usize = 48_000 * RECORD_SECONDS;
/// The voice check's take: a quiet start, then the script read out loud.
pub const VOICE_CHECK_SECONDS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingState {
    Idle,
    Recording,
    Ready,
    Playing,
}

/// ~1 Hz status for the UI (mirrors `HostStatus` in app/src/lib/types.ts).
#[derive(Clone, Debug, Serialize)]
pub struct HostStatus {
    pub running: bool,
    pub backend: String,
    pub error: Option<String>,
    pub vb_cable_missing: bool,
    pub capture_name: String,
    pub render_name: String,
    pub idle: bool,
    pub live_in: Vec<LiveSession>,
    pub cpu_load: f32,
    pub latency_ms: f32,
    pub io_latency_ms: f32,
    pub late_blocks: u64,
    pub blocks: u64,
    pub manual_mute: bool,
    pub calibration: CalibrationPhase,
    pub calib_floor_db: Option<f32>,
    pub calib_suggested_trim_db: Option<f32>,
    pub calib_talker_db: Option<f32>,
    /// Progress through the current calibration step, 0..1.
    pub calib_progress: f32,
    pub ml_decision: String,
    pub denoiser: DenoiserKind,
    pub rebuilding: bool,
    pub ssid: Option<String>,
    pub recording: RecordingState,
    pub monitor: bool,
    /// The live monitor plays the raw mic (time-aligned with the processed sound) instead of
    /// Resona's output. Headphones only: the call keeps hearing Resona.
    pub monitor_raw: bool,
    /// The playback device the monitor is using right now (empty when none could be opened).
    pub monitor_device: String,
    /// How the monitor and "Hear yourself" playback are rendered (a call simulation or direct).
    pub listen_as: ListenAs,
    /// Extra delay before you hear yourself in the live monitor.
    pub monitor_delay_ms: u32,
    /// Roughly how long after you speak you hear it in the monitor: engine + I/O + call
    /// simulation + the chosen delay + the output buffer.
    pub monitor_latency_ms: f32,
    /// The mic has sent only digital silence for a few seconds: usually Windows blocking desktop
    /// apps from the microphone, or a muted/unplugged device.
    pub mic_silent: bool,
    /// "Only my voice".
    pub voice_id: VoiceIdStatus,
}

/// "Only my voice" for the UI.
#[derive(Clone, Debug, Serialize, Default)]
pub struct VoiceIdStatus {
    /// The speaker model is available (false only if it failed to load).
    pub available: bool,
    /// Resona knows the user's voice on the current microphone.
    pub learned: bool,
    /// Seconds of speech that voiceprint was learned from.
    pub learned_secs: f32,
    /// Some voice was learned on another microphone (so "learn it for this mic" makes sense).
    pub learned_elsewhere: bool,
    /// Right now: "unknown", "me" or "other" (another voice is being kept out).
    pub verdict: &'static str,
    /// The last attempt to learn: "learned", "too_short" or "" (none yet), and a counter that
    /// changes with each attempt.
    pub last_result: &'static str,
    pub result_gen: u64,
}

/// Which audio backend to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendChoice {
    /// WASAPI on Windows (mic → VB-CABLE); the demo backend elsewhere.
    Auto,
    /// Synthetic input, no devices (UI development, screenshots).
    Demo,
}

enum BackendInfo {
    Demo,
    #[cfg(windows)]
    Wasapi(Arc<resona_wasapi::win::BackendShared>),
}

type AudioResult = (Tapped<Engine>, anyhow::Result<resona_engine::RunStats>);

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<AudioResult>,
    info: BackendInfo,
}

/// Monitor / playback output.
struct Player {
    tx: rtrb::Producer<f32>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    capacity: usize,
}

impl Player {
    /// The player thread is still running (it ends only on stop, or if COM can't start).
    fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    fn open(demo: bool, device: Arc<Mutex<String>>) -> Self {
        let capacity = 48_000 / 5; // 200 ms
        let (tx, rx) = rtrb::RingBuffer::new(capacity);
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("resona-player".into())
            .spawn(move || {
                #[cfg(windows)]
                if !demo {
                    // It retries every 500 ms while no device opens: log each outage once.
                    let mut warned = false;
                    let r = resona_wasapi::win::run_player(rx, &s, |r| match r {
                        Ok(name) => {
                            *device.lock().unwrap() = name;
                            warned = false;
                        }
                        Err(e) => {
                            device.lock().unwrap().clear();
                            if !warned {
                                log::warn!("monitor output unavailable: {e:#}");
                                warned = true;
                            }
                        }
                    });
                    device.lock().unwrap().clear();
                    if let Err(e) = r {
                        log::warn!("player stopped: {e:#}");
                    }
                    return;
                }
                let _ = demo;
                *device.lock().unwrap() = "Demo output".into();
                null_player(rx, &s);
                device.lock().unwrap().clear();
            })
            .ok();
        Self {
            tx,
            stop,
            thread,
            capacity,
        }
    }
    fn drained(&self) -> bool {
        self.tx.slots() == self.capacity
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Consumes samples in real time without a device (demo / non-Windows).
fn null_player(mut rx: rtrb::Consumer<f32>, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(10));
        let n = rx.slots().min(480);
        if let Ok(c) = rx.read_chunk(n) {
            c.commit_all();
        }
    }
}

/// Longest monitor delay (a "say it, then hear it back" loop).
pub const MAX_MONITOR_DELAY_MS: u32 = 5_000;
/// The monitor never lets more than this much audio queue for the headphones beyond the chosen
/// delay (clock drift between mic and headphones would otherwise make it creep later).
const MONITOR_MAX_QUEUE: usize = 48 * 80;
/// Output buffering of the monitor device, for the latency estimate.
const MONITOR_OUTPUT_MS: f32 = 20.0;

struct TapCtl {
    rec: RecordingState,
    /// Samples to record before the take is ready.
    rec_len: usize,
    /// Late noise-removal blocks when the take started (dropouts during it are the difference).
    rec_late0: u64,
    /// The last voice check of this take (saved with it).
    report: Option<VoiceReport>,
    before: Vec<f32>,
    after: Vec<f32>,
    /// What "Hear yourself" plays: the chosen take rendered through `listen`, and the position.
    play: Option<(bool, usize)>,
    play_src: Vec<f32>,
    monitor: bool,
    /// Monitor the raw mic instead of the output, delayed by `raw_lag` samples so both line up.
    monitor_raw: bool,
    raw_hist: VecDeque<f32>,
    raw_lag: usize,
    player: Option<Player>,
    /// Name of the playback device the player has open (written by the player thread).
    player_device: Arc<Mutex<String>>,
    listen: ListenAs,
    delay_ms: u32,
    /// Monitor path: call simulation, then the delay line.
    sim: Option<CallSim>,
    delay: VecDeque<f32>,
    block: Vec<f32>,
    sim_out: Vec<f32>,
}

impl TapCtl {
    fn new() -> Self {
        Self {
            rec: RecordingState::Idle,
            rec_len: RECORD_SAMPLES,
            rec_late0: 0,
            report: None,
            before: Vec::new(),
            after: Vec::new(),
            play: None,
            play_src: Vec::new(),
            monitor: false,
            monitor_raw: false,
            raw_hist: VecDeque::with_capacity(48 * 400),
            raw_lag: 0,
            player: None,
            player_device: Arc::new(Mutex::new(String::new())),
            listen: ListenAs::Direct,
            delay_ms: 0,
            sim: None,
            delay: VecDeque::with_capacity(48 * MAX_MONITOR_DELAY_MS as usize + 4_800),
            block: Vec::with_capacity(4_800),
            sim_out: Vec::with_capacity(9_600),
        }
    }

    /// Monitor audio from this pass of the tap worker: simulate, delay, hand to the headphones.
    fn feed_monitor(&mut self) {
        self.sim_out.clear();
        match self.sim.as_mut() {
            Some(sim) => sim.process(&self.block, &mut self.sim_out),
            None => self.sim_out.extend_from_slice(&self.block),
        }
        self.delay.extend(self.sim_out.iter().copied());
        let keep = self.delay_ms as usize * 48;
        while self.delay.len() > keep {
            let v = self.delay.pop_front().unwrap_or(0.0);
            if let Some(p) = self.player.as_mut() {
                if p.capacity - p.tx.slots() < MONITOR_MAX_QUEUE {
                    let _ = p.tx.push(v);
                }
            }
        }
    }

    /// (Re)open the player if there is none or its thread has ended.
    fn ensure_player(&mut self, demo: bool) {
        if !self.player.as_ref().is_some_and(Player::alive) {
            self.player = None;
            self.player = Some(Player::open(demo, self.player_device.clone()));
        }
    }

    /// One tapped sample pair into the monitor block: Resona's output, or the raw mic delayed
    /// to line up with it.
    fn monitor_sample(&mut self, raw: f32, out: f32) {
        self.raw_hist.push_back(raw);
        let mut aligned = 0.0;
        while self.raw_hist.len() > self.raw_lag {
            aligned = self.raw_hist.pop_front().unwrap_or(0.0);
        }
        if self.raw_lag == 0 {
            aligned = raw;
        }
        self.block
            .push(if self.monitor_raw { aligned } else { out });
    }

    fn render_take(&self, after: bool) -> Vec<f32> {
        let src = if after { &self.after } else { &self.before };
        match CallSim::new(self.listen) {
            Ok(mut sim) if self.listen != ListenAs::Direct => {
                let mut out = Vec::with_capacity(src.len() + 960);
                for block in src.chunks(480) {
                    sim.process(block, &mut out);
                }
                out
            }
            _ => src.clone(),
        }
    }
}

pub struct AudioHost {
    ctl: Arc<Controller>,
    demo: bool,
    running: Mutex<Option<Running>>,
    parked: Mutex<Option<Tapped<Engine>>>,
    last_error: Mutex<Option<String>>,
    meters: Mutex<(rtrb::Consumer<MeterFrame>, MeterAggregator)>,
    tap_on: Arc<AtomicBool>,
    tap: Arc<Mutex<TapCtl>>,
    tap_stop: Arc<AtomicBool>,
    tap_thread: Mutex<Option<JoinHandle<()>>>,
    ssid: Mutex<Option<String>>,
    /// No app has read the Resona mic for a while (from the backend).
    no_listener: Arc<AtomicBool>,
    /// Something here needs live audio: the window is open, or a calibration, recording, playback
    /// or monitor is running. Keeps the engine out of its power-saving idle mode.
    awake: Arc<AtomicBool>,
    ui_visible: AtomicBool,
    /// Since when the mic has delivered nothing but digital zeros (Windows privacy block, muted
    /// or broken device).
    zero_since: Mutex<Option<Instant>>,
    voice: Mutex<VoiceState>,
}

/// Voiceprints and what has been applied to the engine.
#[derive(Default)]
struct VoiceState {
    store: VoiceStore,
    /// The mic whose voiceprint the engine has (None = nothing applied yet).
    applied_mic: Option<String>,
    seen_gen: u64,
    last_result: &'static str,
    result_gen: u64,
    /// A voice check is learning the voice.
    checking: bool,
}

impl AudioHost {
    /// Build the engine (loads models; ~1–2 s) and start audio. Never fails because of devices: a
    /// device problem is reported in [`HostStatus::error`] and retried on [`Self::restart`].
    pub fn start(
        params: EngineParams,
        backend: BackendChoice,
        capture_id: Option<String>,
    ) -> anyhow::Result<Arc<Self>> {
        let (engine, ctl) = resona_engine::create(params, MlMode::Auto, true)?;
        let meters = ctl
            .take_meters()
            .ok_or_else(|| anyhow::anyhow!("meter stream already taken"))?;
        let (tapped, tap_rx, tap_on) = Tapped::new(engine, 0.5);
        let demo = backend == BackendChoice::Demo || !cfg!(windows);
        let host = Arc::new(Self {
            ctl: Arc::new(ctl),
            demo,
            running: Mutex::new(None),
            parked: Mutex::new(Some(tapped)),
            last_error: Mutex::new(None),
            meters: Mutex::new((meters, MeterAggregator::default())),
            tap_on,
            tap: Arc::new(Mutex::new(TapCtl::new())),
            tap_stop: Arc::new(AtomicBool::new(false)),
            tap_thread: Mutex::new(None),
            ssid: Mutex::new(None),
            no_listener: Arc::new(AtomicBool::new(false)),
            awake: Arc::new(AtomicBool::new(false)),
            ui_visible: AtomicBool::new(false),
            zero_since: Mutex::new(None),
            voice: Mutex::new(VoiceState::default()),
        });
        // Calibration's talking step learns the user's voice too.
        host.ctl
            .voice_id()
            .learn_on_calibration
            .store(true, Ordering::Relaxed);
        host.spawn_tap_worker(tap_rx);
        host.launch(capture_id);
        Ok(host)
    }

    pub fn controller(&self) -> &Controller {
        &self.ctl
    }

    /// Where voiceprints are kept (the app's data directory); loads the ones learned before.
    pub fn set_voice_dir(&self, dir: &std::path::Path) {
        let mut v = self.voice.lock().unwrap();
        v.store = VoiceStore::load(dir);
        v.applied_mic = None;
    }

    /// Forget the user's voice on every microphone.
    pub fn forget_voices(&self) {
        let mut v = self.voice.lock().unwrap();
        v.store.forget();
        v.applied_mic = None;
        self.ctl.set_voiceprint(None);
    }

    /// Keep the engine's voiceprint in step: save what calibration or a voice check learned, and
    /// switch voiceprints when the microphone changes.
    fn voice_tick(&self, mic: &str, recording: bool) -> VoiceIdStatus {
        let vid = self.ctl.voice_id();
        let mut v = self.voice.lock().unwrap();
        if v.checking && !recording {
            v.checking = false;
            self.ctl.set_voice_enrolling(false);
        }
        let (gen, learned) = vid.learned();
        if gen != v.seen_gen {
            v.seen_gen = gen;
            v.result_gen += 1;
            match learned {
                Some(Enrolled::Learned(p)) => {
                    let p = v.store.learn(mic, p);
                    self.ctl.set_voiceprint(Some(p));
                    v.applied_mic = Some(mic.to_string());
                    v.last_result = "learned";
                }
                _ => v.last_result = "too_short",
            }
        }
        // No mic name (the device is missing): keep what's applied.
        if !mic.is_empty() && v.applied_mic.as_deref() != Some(mic) {
            self.ctl.set_voiceprint(v.store.get(mic).cloned());
            v.applied_mic = Some(mic.to_string());
        }
        let print = v.store.get(mic);
        VoiceIdStatus {
            available: vid.model.load(Ordering::Relaxed) != 2,
            learned: print.is_some(),
            learned_secs: print.map(|p| p.speech_secs).unwrap_or(0.0),
            learned_elsewhere: print.is_none() && !v.store.is_empty(),
            verdict: match vid.verdict.load(Ordering::Relaxed) {
                1 => "me",
                2 => "other",
                _ => "unknown",
            },
            last_result: v.last_result,
            result_gen: v.result_gen,
        }
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    fn launch(&self, capture_id: Option<String>) {
        let Some(mut tapped) = self.parked.lock().unwrap().take() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (mut backend, info): (Box<dyn AudioBackend + Send>, BackendInfo) =
            self.make_backend(capture_id);
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("resona-audio".into())
            .spawn(move || {
                let r = backend.run(&mut tapped, &s);
                (tapped, r)
            })
            .expect("spawn audio thread");
        *self.running.lock().unwrap() = Some(Running { stop, thread, info });
    }

    #[cfg(windows)]
    fn make_backend(
        &self,
        capture_id: Option<String>,
    ) -> (Box<dyn AudioBackend + Send>, BackendInfo) {
        if self.demo {
            return (
                Box::new(crate::demo::DemoBackend::default()),
                BackendInfo::Demo,
            );
        }
        let mut be = resona_wasapi::win::WasapiBackend::new(resona_wasapi::WasapiConfig {
            capture_id,
            ..Default::default()
        });
        let ctl = self.ctl.clone();
        let no_listener = self.no_listener.clone();
        let awake = self.awake.clone();
        be.on_idle(move |idle| {
            no_listener.store(idle, Ordering::Relaxed);
            ctl.set_idle(idle && !awake.load(Ordering::Relaxed));
        });
        let shared = be.shared();
        (Box::new(be), BackendInfo::Wasapi(shared))
    }

    #[cfg(not(windows))]
    fn make_backend(
        &self,
        _capture_id: Option<String>,
    ) -> (Box<dyn AudioBackend + Send>, BackendInfo) {
        (
            Box::new(crate::demo::DemoBackend::default()),
            BackendInfo::Demo,
        )
    }

    /// Stop the audio thread and get the engine back.
    fn halt(&self) {
        let r = self.running.lock().unwrap().take();
        if let Some(r) = r {
            r.stop.store(true, Ordering::Release);
            match r.thread.join() {
                Ok((tapped, res)) => {
                    if let Err(e) = res {
                        *self.last_error.lock().unwrap() = Some(format!("{e:#}"));
                    }
                    *self.parked.lock().unwrap() = Some(tapped);
                }
                Err(_) => log::error!("audio thread panicked"),
            }
        }
    }

    /// Re-open the devices (new microphone chosen, or retry after an error).
    pub fn restart(&self, capture_id: Option<String>) {
        self.halt();
        *self.last_error.lock().unwrap() = None;
        self.launch(capture_id);
    }

    /// If the audio thread ended on its own (device error), collect the engine and the error.
    fn reap(&self) {
        let finished = self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.thread.is_finished())
            .unwrap_or(false);
        if finished {
            self.halt();
        }
    }

    pub fn shutdown(&self) {
        self.tap_stop.store(true, Ordering::Release);
        if let Some(t) = self.tap_thread.lock().unwrap().take() {
            let _ = t.join();
        }
        self.halt();
    }

    // ---- metering & status ----

    /// Drain engine meter frames and return one UI frame (call at ~30 Hz).
    pub fn poll_meters(&self) -> Option<UiMeters> {
        let mut g = self.meters.lock().unwrap();
        let (rx, agg) = &mut *g;
        let (mut frames, mut zero) = (0, true);
        while let Ok(f) = rx.pop() {
            agg.push(&f);
            frames += 1;
            zero &= f.in_peak == 0.0;
        }
        {
            let mut z = self.zero_since.lock().unwrap();
            *z = match (frames, zero) {
                (0, _) | (_, false) => None, // no audio flowing (idle/stopped), or a real signal
                (_, true) => Some(z.unwrap_or_else(Instant::now)),
            };
        }
        self.ctl.housekeeping();
        agg.take()
    }

    /// The main window was shown or hidden. While it's visible the engine stays awake, so the
    /// meters, calibration and "Hear yourself" work even when no call app is using the mic.
    pub fn set_ui_visible(&self, visible: bool) {
        self.ui_visible.store(visible, Ordering::Relaxed);
        self.refresh_idle(self.ctl.status().calibration);
    }

    pub fn start_calibration(&self, skip_speech: bool) {
        self.ctl.start_calibration(skip_speech);
        self.refresh_idle(CalibrationPhase::Silence);
    }

    /// Idle (AI off, silence out, no meters) only when no app is listening *and* nothing here
    /// needs audio.
    fn refresh_idle(&self, calibration: CalibrationPhase) {
        let busy = {
            let t = self.tap.lock().unwrap();
            t.rec == RecordingState::Recording || t.monitor || t.play.is_some()
        };
        let calibrating = self.ctl.calibration_pending()
            || matches!(
                calibration,
                CalibrationPhase::Silence | CalibrationPhase::Speech
            );
        let awake = self.ui_visible.load(Ordering::Relaxed) || busy || calibrating;
        self.awake.store(awake, Ordering::Relaxed);
        self.ctl
            .set_idle(self.no_listener.load(Ordering::Relaxed) && !awake);
    }

    pub fn set_ssid(&self, ssid: Option<String>) {
        *self.ssid.lock().unwrap() = ssid;
    }

    pub fn status(&self) -> HostStatus {
        self.reap();
        self.refresh_idle(self.ctl.status().calibration);
        let st = self.ctl.status();
        let run = self.running.lock().unwrap();
        let tap = self.tap.lock().unwrap();
        let nan = |v: f32| if v.is_finite() { Some(v) } else { None };
        let mut s = HostStatus {
            running: run.is_some(),
            backend: if self.demo {
                "demo".into()
            } else {
                "wasapi".into()
            },
            error: self.last_error.lock().unwrap().clone(),
            vb_cable_missing: false,
            capture_name: "Demo microphone".into(),
            render_name: "Demo output".into(),
            // "No app is using the Resona mic" (the UI's standby), even while the engine is kept
            // awake for the window.
            idle: self.no_listener.load(Ordering::Relaxed),
            live_in: Vec::new(),
            cpu_load: st.cpu_load,
            latency_ms: st.latency_ms,
            io_latency_ms: 0.0,
            late_blocks: st.late_blocks,
            blocks: st.blocks,
            manual_mute: st.manual_mute,
            calibration: st.calibration,
            calib_floor_db: nan(st.calib_floor_db),
            calib_suggested_trim_db: if st.calibration == CalibrationPhase::Done {
                nan(st.calib_suggested_trim_db)
            } else {
                None
            },
            calib_talker_db: nan(st.calib_talker_db),
            calib_progress: st.calib_progress,
            ml_decision: st.ml_decision,
            denoiser: st.denoiser,
            rebuilding: self.ctl.is_rebuilding(),
            ssid: self.ssid.lock().unwrap().clone(),
            recording: tap.rec,
            monitor: tap.monitor,
            monitor_raw: tap.monitor_raw,
            monitor_device: if tap.monitor {
                tap.player_device.lock().unwrap().clone()
            } else {
                String::new()
            },
            listen_as: tap.listen,
            monitor_delay_ms: tap.delay_ms,
            monitor_latency_ms: 0.0,
            mic_silent: self
                .zero_since
                .lock()
                .unwrap()
                .is_some_and(|t| t.elapsed() >= MIC_SILENT_AFTER),
            voice_id: VoiceIdStatus::default(),
        };
        if let Some(r) = run.as_ref() {
            match &r.info {
                BackendInfo::Demo => {
                    s.live_in = vec![LiveSession {
                        pid: 0,
                        app: "Demo".into(),
                        active: true,
                    }];
                    s.io_latency_ms = 10.0;
                }
                #[cfg(windows)]
                BackendInfo::Wasapi(sh) => {
                    s.vb_cable_missing = sh.vb_cable_missing.load(Ordering::Relaxed);
                    s.capture_name = sh.capture_name.lock().unwrap().clone();
                    s.render_name = sh.render_name.lock().unwrap().clone();
                    s.live_in = sh.live_in.lock().unwrap().clone();
                    s.io_latency_ms = (sh.device_latency_us.load(Ordering::Relaxed)
                        + sh.buffer_latency_us.load(Ordering::Relaxed))
                        as f32
                        / 1000.0;
                }
            }
        }
        s.monitor_latency_ms = s.latency_ms
            + s.io_latency_ms / 2.0
            + s.listen_as.latency_ms()
            + s.monitor_delay_ms as f32
            + MONITOR_OUTPUT_MS;
        s.voice_id = self.voice_tick(&s.capture_name, s.recording == RecordingState::Recording);
        s
    }

    pub fn latency(&self) -> LatencyReport {
        self.ctl.latency_report()
    }

    pub fn devices(&self) -> Vec<Endpoint> {
        #[cfg(windows)]
        if !self.demo {
            return resona_wasapi::win::capture_endpoints().unwrap_or_default();
        }
        vec![Endpoint {
            id: "demo".into(),
            name: "Demo microphone".into(),
            is_default: true,
            is_headphones: false,
        }]
    }

    pub fn render_devices(&self) -> Vec<Endpoint> {
        #[cfg(windows)]
        if !self.demo {
            return resona_wasapi::win::render_endpoints().unwrap_or_default();
        }
        Vec::new()
    }

    // ---- record / playback / monitor ----

    fn spawn_tap_worker(self: &Arc<Self>, mut rx: rtrb::Consumer<f32>) {
        let tap = self.tap.clone();
        let on = self.tap_on.clone();
        let stop = self.tap_stop.clone();
        let demo = self.demo;
        let t = std::thread::Builder::new()
            .name("resona-tap".into())
            .spawn(move || {
                let mut scratch: Vec<f32> = Vec::with_capacity(48_000);
                let mut fast = false;
                while !stop.load(Ordering::Acquire) {
                    // Poll quickly while monitoring so you hear yourself as early as possible.
                    std::thread::sleep(Duration::from_millis(if fast { 2 } else { 10 }));
                    let mut g = tap.lock().unwrap();
                    let c = &mut *g;
                    let n = rx.slots() & !1;
                    if let Ok(chunk) = rx.read_chunk(n) {
                        let (a, b) = chunk.as_slices();
                        scratch.clear();
                        scratch.extend_from_slice(a);
                        scratch.extend_from_slice(b);
                        chunk.commit_all();
                        c.block.clear();
                        for pair in scratch.chunks_exact(2) {
                            if c.rec == RecordingState::Recording {
                                c.before.push(pair[0]);
                                c.after.push(pair[1]);
                            }
                            if c.monitor {
                                c.monitor_sample(pair[0], pair[1]);
                            }
                        }
                        if c.monitor {
                            c.feed_monitor();
                        }
                    }
                    fast = c.monitor;
                    if c.rec == RecordingState::Recording && c.after.len() >= c.rec_len {
                        let n = c.rec_len;
                        c.before.truncate(n);
                        c.after.truncate(n);
                        c.rec = RecordingState::Ready;
                    }
                    if let Some((after, pos)) = c.play {
                        c.ensure_player(demo);
                        let src = &c.play_src;
                        let p = c.player.as_mut().unwrap();
                        let take = p.tx.slots().min(src.len().saturating_sub(pos));
                        for &v in &src[pos..pos + take] {
                            let _ = p.tx.push(v);
                        }
                        let pos = pos + take;
                        if pos >= src.len() && p.drained() {
                            c.play = None;
                            c.rec = RecordingState::Ready;
                        } else {
                            c.play = Some((after, pos));
                        }
                    }
                    if c.play.is_none() && !c.monitor && c.player.is_some() {
                        c.player = None;
                    }
                    on.store(
                        c.rec == RecordingState::Recording || c.monitor,
                        Ordering::Relaxed,
                    );
                }
            })
            .expect("spawn tap thread");
        *self.tap_thread.lock().unwrap() = Some(t);
    }

    /// The 10-second before/after test.
    pub fn record_start(&self) {
        self.record_start_for(RECORD_SECONDS);
    }

    /// Record the raw mic and Resona's output together for up to `seconds`.
    pub fn record_start_for(&self, seconds: usize) {
        let late = self.ctl.status().late_blocks;
        let mut c = self.tap.lock().unwrap();
        let len = 48_000 * seconds.clamp(1, VOICE_CHECK_SECONDS);
        c.play = None;
        c.rec_len = len;
        c.rec_late0 = late;
        c.report = None;
        c.before = Vec::with_capacity(len + 4_800);
        c.after = Vec::with_capacity(len + 4_800);
        c.rec = RecordingState::Recording;
        self.tap_on.store(true, Ordering::Relaxed);
        drop(c);
        // A voice check (the user reading the script) also learns their voice.
        if seconds >= VOICE_CHECK_SECONDS {
            self.voice.lock().unwrap().checking = true;
            self.ctl.set_voice_enrolling(true);
        }
        self.refresh_idle(self.ctl.status().calibration);
    }

    /// End the take now (the voice check's "Done" button).
    pub fn record_finish(&self) {
        let mut c = self.tap.lock().unwrap();
        if c.rec == RecordingState::Recording {
            c.rec = RecordingState::Ready;
            self.tap_on.store(c.monitor, Ordering::Relaxed);
        }
    }

    /// Measure the take (raw mic against Resona's output) and explain it. `simple` is the
    /// current main-screen sliders, which the suggestion starts from.
    pub fn voice_report(&self, simple: SimpleControls) -> anyhow::Result<VoiceReport> {
        let lag = self.raw_lag();
        let late = self.ctl.status().late_blocks;
        let (raw, out, late0) = {
            let c = self.tap.lock().unwrap();
            anyhow::ensure!(
                matches!(c.rec, RecordingState::Ready | RecordingState::Playing),
                "nothing recorded yet"
            );
            (c.before.clone(), c.after.clone(), c.rec_late0)
        };
        let rep = voicecheck::analyse(
            &raw,
            &out,
            voicecheck::Context {
                lag,
                dropouts: late.saturating_sub(late0),
                noise_removal: simple.noise_removal,
                richness: simple.richness,
            },
        );
        self.tap.lock().unwrap().report = Some(rep.clone());
        Ok(rep)
    }

    /// Save the take as two lined-up WAV files (raw mic, Resona) plus the report, in a new
    /// numbered folder under `parent`. Only when the user asks (docs/PRIVACY.md).
    pub fn save_take(&self, parent: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
        let lag = self.raw_lag();
        let (raw, out, report) = {
            let c = self.tap.lock().unwrap();
            anyhow::ensure!(
                matches!(c.rec, RecordingState::Ready | RecordingState::Playing),
                "nothing recorded yet"
            );
            (c.before.clone(), c.after.clone(), c.report.clone())
        };
        std::fs::create_dir_all(parent)?;
        let dir = (1..10_000)
            .map(|i| parent.join(format!("Voice check {i}")))
            .find(|d| !d.exists())
            .ok_or_else(|| anyhow::anyhow!("too many voice checks in {}", parent.display()))?;
        std::fs::create_dir(&dir)?;
        let n = raw.len().min(out.len().saturating_sub(lag));
        write_wav(&dir.join("1 - raw mic.wav"), &raw[..n])?;
        write_wav(
            &dir.join("2 - with Resona.wav"),
            &out[lag.min(out.len())..][..n],
        )?;
        if let Some(r) = report {
            std::fs::write(dir.join("report.json"), serde_json::to_string_pretty(&r)?)?;
        }
        Ok(dir)
    }

    pub fn playback(&self, after: bool) -> anyhow::Result<()> {
        let mut c = self.tap.lock().unwrap();
        anyhow::ensure!(
            matches!(c.rec, RecordingState::Ready | RecordingState::Playing),
            "nothing recorded yet"
        );
        c.play_src = c.render_take(after);
        c.play = Some((after, 0));
        c.rec = RecordingState::Playing;
        drop(c);
        self.refresh_idle(self.ctl.status().calibration);
        Ok(())
    }

    pub fn stop_playback(&self) {
        let mut c = self.tap.lock().unwrap();
        if c.play.take().is_some() {
            c.rec = RecordingState::Ready;
            if !c.monitor {
                c.player = None;
            }
        }
    }

    /// How the monitor and playback sound (`ListenAs`) and the monitor's extra delay.
    pub fn set_listen(&self, listen: ListenAs, delay_ms: u32) {
        let mut c = self.tap.lock().unwrap();
        let delay_ms = delay_ms.min(MAX_MONITOR_DELAY_MS);
        if c.listen != listen || c.sim.is_none() {
            c.listen = listen;
            c.sim = match listen {
                ListenAs::Direct => None,
                l => CallSim::new(l)
                    .map_err(|e| log::warn!("call simulation unavailable: {e:#}"))
                    .ok(),
            };
        }
        c.delay_ms = delay_ms;
        let keep = delay_ms as usize * 48;
        while c.delay.len() > keep {
            c.delay.pop_front();
        }
    }

    pub fn set_monitor(&self, on: bool) {
        let mut c = self.tap.lock().unwrap();
        c.monitor = on;
        if !on {
            c.delay.clear();
            c.raw_hist.clear();
        }
        if on {
            c.raw_lag = self.raw_lag();
            c.ensure_player(self.demo);
        }
        self.tap_on
            .store(on || c.rec == RecordingState::Recording, Ordering::Relaxed);
        drop(c);
        self.refresh_idle(self.ctl.status().calibration);
    }

    /// Live monitor source: the raw mic (`true`) or what the call hears (`false`). Headphones only.
    pub fn set_monitor_raw(&self, raw: bool) {
        let lag = self.raw_lag();
        let mut c = self.tap.lock().unwrap();
        c.monitor_raw = raw;
        c.raw_lag = lag;
    }

    /// Engine latency in samples: how far the raw mic is ahead of Resona's output.
    fn raw_lag(&self) -> usize {
        (self.ctl.latency_report().engine_total_ms * 48.0).round() as usize
    }

    /// Forget the recording (called when the "Hear yourself" panel closes; docs/PRIVACY.md).
    pub fn discard_recording(&self) {
        let mut c = self.tap.lock().unwrap();
        c.report = None;
        c.play = None;
        c.play_src = Vec::new();
        c.before = Vec::new();
        c.after = Vec::new();
        c.rec = RecordingState::Idle;
        if !c.monitor {
            c.player = None;
        }
        self.tap_on.store(c.monitor, Ordering::Relaxed);
    }

    pub fn recording_state(&self) -> RecordingState {
        self.tap.lock().unwrap().rec
    }
}

impl Drop for AudioHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 16-bit 48 kHz mono WAV: plays everywhere (Windows' players, browsers, Drive previews).
fn write_wav(path: &std::path::Path, x: &[f32]) -> anyhow::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for &v in x {
        w.write_sample((v.clamp(-1.0, 1.0) * 32_767.0).round() as i16)?;
    }
    w.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn wait_for(mut f: impl FnMut() -> bool, secs: f64) -> bool {
        let t = Instant::now();
        while t.elapsed().as_secs_f64() < secs {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn demo_host_meters_status_restart() {
        let p = EngineParams {
            denoiser: DenoiserKind::Off,
            ..Default::default()
        }; // no model files needed
        let host = AudioHost::start(p, BackendChoice::Demo, None).unwrap();
        assert!(wait_for(
            || host
                .poll_meters()
                .map(|m| m.in_rms_db > -60.0)
                .unwrap_or(false),
            5.0
        ));
        let s = host.status();
        assert!(s.running);
        assert_eq!(s.backend, "demo");
        assert!(s.latency_ms > 0.0);
        let b0 = s.blocks;
        host.restart(None);
        assert!(
            wait_for(|| host.status().blocks > b0 + 20, 5.0),
            "engine keeps running after restart"
        );
        host.controller().set_manual_mute(true);
        assert!(host.status().manual_mute);
        host.shutdown();
        assert!(!host.status().running);
    }

    /// With no app on the Resona mic the engine idles (no meters, no calibration) — but not while
    /// the window is open or a calibration or recording needs the mic.
    #[test]
    fn stays_awake_while_window_or_calibration_needs_audio() {
        let p = EngineParams {
            denoiser: DenoiserKind::Off,
            ..Default::default()
        };
        let host = AudioHost::start(p, BackendChoice::Demo, None).unwrap();
        let meters_flow = |h: &AudioHost| {
            h.poll_meters();
            wait_for(|| h.poll_meters().is_some(), 1.0)
        };
        // A block already in flight when idle switches on can still publish one frame.
        let meters_stop = |h: &AudioHost| {
            wait_for(
                || {
                    h.poll_meters();
                    std::thread::sleep(Duration::from_millis(100));
                    h.poll_meters().is_none()
                },
                3.0,
            )
        };
        assert!(meters_flow(&host));
        // The backend reports that nobody has read the mic for a while.
        host.no_listener.store(true, Ordering::Relaxed);
        host.set_ui_visible(false);
        assert!(
            host.controller().status().idle,
            "hidden + no listener → idle"
        );
        assert!(host.status().idle, "UI shows standby");
        assert!(meters_stop(&host), "idle engine publishes no meters");

        host.set_ui_visible(true);
        assert!(!host.controller().status().idle, "window open → awake");
        assert!(host.status().idle, "still 'no app is using the mic'");
        assert!(meters_flow(&host), "meters move while the window is open");

        host.set_ui_visible(false);
        assert!(host.controller().status().idle);
        host.start_calibration(true);
        assert!(
            !host.controller().status().idle,
            "calibration wakes the engine"
        );
        assert!(
            wait_for(|| host.status().calibration == CalibrationPhase::Done, 10.0),
            "calibration completes with the window hidden"
        );
        host.status(); // calibration over → back to idle
        assert!(host.controller().status().idle);

        host.record_start();
        assert!(
            !host.controller().status().idle,
            "recording wakes the engine"
        );
        host.discard_recording();
        host.status();
        assert!(host.controller().status().idle);
        host.shutdown();
    }

    #[test]
    fn monitor_delay_line_and_queue_bound() {
        let mut c = TapCtl::new();
        let (tx, mut rx) = rtrb::RingBuffer::new(9_600);
        c.player = Some(Player {
            tx,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            capacity: 9_600,
        });
        // Delay 0: a block goes straight to the headphones.
        c.block = (0..480).map(|i| i as f32).collect();
        c.feed_monitor();
        assert_eq!(rx.slots(), 480);
        assert_eq!(rx.pop().unwrap(), 0.0);
        while rx.pop().is_ok() {}

        // 50 ms delay: 200 ms in, 150 ms out — but never more than the queue bound waiting.
        c.delay_ms = 50;
        for k in 0..20 {
            c.block = (0..480).map(|i| (k * 480 + i) as f32).collect();
            c.feed_monitor();
        }
        assert_eq!(c.delay.len(), 2_400);
        assert_eq!(rx.slots(), MONITOR_MAX_QUEUE);
        assert_eq!(rx.pop().unwrap(), 0.0, "oldest sample first");

        // Without a player the delay line still can't grow past the delay.
        c.player = None;
        c.feed_monitor();
        assert_eq!(c.delay.len(), 2_400);
    }

    #[test]
    fn raw_monitor_lines_up_with_the_processed_sound() {
        let mut c = TapCtl::new();
        c.raw_lag = 100;
        // Raw sample i arrives with the output of raw sample i − 100 (the engine's latency).
        for i in 0..300 {
            c.monitor_sample(i as f32, (i as f32 - 100.0).max(0.0));
        }
        let processed = std::mem::take(&mut c.block);
        c.monitor_raw = true;
        for i in 300..600 {
            c.monitor_sample(i as f32, (i as f32 - 100.0).max(0.0));
        }
        // Switching to raw continues exactly where the processed sound was: no jump in time.
        assert_eq!(processed[299], 199.0);
        assert_eq!(c.block[0], 200.0);
        assert_eq!(c.block[299], 499.0);
    }

    #[test]
    fn voiceprint_follows_the_mic_and_can_be_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let mut emb = vec![0.0f32; resona_ai::speaker::EMB_DIM];
        emb[3] = 1.0;
        let vp = resona_engine::voiceid::Voiceprint {
            emb,
            self_mean: 0.7,
            self_low: 0.66,
            speech_secs: 6.0,
        };
        let mut store = VoiceStore::load(dir.path());
        store.learn("Some USB mic", vp.clone());
        let host = AudioHost::start(EngineParams::default(), BackendChoice::Demo, None).unwrap();
        host.set_voice_dir(dir.path());
        // Learned on another mic only: not active on the demo mic.
        let st = host.status().voice_id;
        assert!(!st.learned && st.learned_elsewhere);
        assert!(!host.ctl.voice_id().active.load(Ordering::Relaxed));
        // Learned on this mic: applied.
        let mut store = VoiceStore::load(dir.path());
        store.learn("Demo microphone", vp);
        host.set_voice_dir(dir.path());
        let st = host.status().voice_id;
        assert!(st.learned && st.learned_secs == 6.0, "{st:?}");
        assert!(host.ctl.voice_id().active.load(Ordering::Relaxed));
        host.forget_voices();
        let st = host.status().voice_id;
        assert!(!st.learned && !st.learned_elsewhere);
        assert!(!host.ctl.voice_id().active.load(Ordering::Relaxed));
        assert!(!VoiceStore::path(dir.path()).exists());
    }

    #[test]
    fn monitor_reopens_a_player_whose_thread_ended() {
        let host = AudioHost::start(EngineParams::default(), BackendChoice::Demo, None).unwrap();
        {
            let mut c = host.tap.lock().unwrap();
            let (tx, _rx) = rtrb::RingBuffer::new(480);
            let dead = std::thread::spawn(|| {});
            while !dead.is_finished() {
                std::thread::yield_now();
            }
            c.player = Some(Player {
                tx,
                stop: Arc::new(AtomicBool::new(false)),
                thread: Some(dead),
                capacity: 480,
            });
        }
        host.set_monitor(true);
        assert!(host.tap.lock().unwrap().player.as_ref().unwrap().alive());
        host.set_monitor_raw(true);
        let st = host.status();
        assert!(st.monitor && st.monitor_raw);
        host.set_monitor(false);
    }

    #[test]
    fn listen_as_renders_playback_through_the_call() {
        let host = AudioHost::start(EngineParams::default(), BackendChoice::Demo, None).unwrap();
        host.set_listen(ListenAs::Phone, 250);
        let st = host.status();
        assert_eq!(st.listen_as, ListenAs::Phone);
        assert_eq!(st.monitor_delay_ms, 250);
        assert!(st.monitor_latency_ms >= 250.0);
        host.set_listen(ListenAs::Call, 99_999);
        assert_eq!(host.status().monitor_delay_ms, MAX_MONITOR_DELAY_MS);
        {
            let mut c = host.tap.lock().unwrap();
            c.after = (0..48_000).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
            c.rec = RecordingState::Ready;
        }
        host.playback(true).unwrap();
        let c = host.tap.lock().unwrap();
        // Rendered through Opus: whole 20 ms packets, not a copy of the take.
        assert_eq!(c.play_src.len(), 48_000);
        assert_ne!(c.play_src, c.after);
        drop(c);
        host.shutdown();
    }

    #[test]
    fn voice_check_reports_and_saves_two_lined_up_wavs() {
        let p = EngineParams {
            denoiser: DenoiserKind::Off,
            ..Default::default()
        };
        let host = AudioHost::start(p, BackendChoice::Demo, None).unwrap();
        assert!(
            host.voice_report(p.simple()).is_err(),
            "nothing recorded yet"
        );
        // A finished take: a 220 Hz tone that comes and goes, Resona's copy `lag` later.
        let lag = host.raw_lag();
        let raw: Vec<f32> = (0..48_000 * 8)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let on = if (t % 2.0) < 1.2 { 1.0 } else { 0.0 };
                0.1 * on * (std::f32::consts::TAU * 220.0 * t).sin() + 1e-4 * ((i % 7) as f32 - 3.0)
            })
            .collect();
        let mut out = vec![0.0f32; lag];
        out.extend(raw.iter().map(|v| v * 0.9));
        out.truncate(raw.len());
        {
            let mut c = host.tap.lock().unwrap();
            c.before = raw;
            c.after = out;
            c.rec = RecordingState::Ready;
        }
        let rep = host.voice_report(p.simple()).unwrap();
        assert!(rep.speech_seconds > 2.0, "{rep:?}");
        assert!(rep.words_cut_pct < 1.0, "{rep:?}");
        let dir = tempfile::tempdir().unwrap();
        let first = host.save_take(dir.path()).unwrap();
        let second = host.save_take(dir.path()).unwrap();
        assert!(first.ends_with("Voice check 1") && second.ends_with("Voice check 2"));
        let read = |name: &str| {
            let r = hound::WavReader::open(first.join(name)).unwrap();
            assert_eq!(r.spec().sample_rate, 48_000);
            r.into_samples::<i16>()
                .map(|s| s.unwrap())
                .collect::<Vec<_>>()
        };
        let (a, b) = (read("1 - raw mic.wav"), read("2 - with Resona.wav"));
        assert_eq!(a.len(), b.len());
        // Lined up: Resona's file is the raw one at 0.9×, sample for sample.
        let i = a.iter().position(|&v| v > 2000).unwrap();
        assert!(
            (b[i] as f32 / a[i] as f32 - 0.9).abs() < 0.02,
            "{} {}",
            a[i],
            b[i]
        );
        assert!(std::fs::read_to_string(first.join("report.json"))
            .unwrap()
            .contains("mic_score"));
        // Closing the panel forgets the take.
        host.discard_recording();
        assert!(host.save_take(dir.path()).is_err());
    }

    #[test]
    fn monitor_and_playback_state_machine() {
        let p = EngineParams {
            denoiser: DenoiserKind::Off,
            ..Default::default()
        };
        let host = AudioHost::start(p, BackendChoice::Demo, None).unwrap();
        assert!(host.playback(true).is_err());
        host.set_monitor(true);
        assert!(host.status().monitor);
        host.set_monitor(false);
        // Shortened recording: fake a finished take to exercise playback.
        {
            let mut c = host.tap.lock().unwrap();
            c.before = vec![0.1; 4800];
            c.after = vec![0.2; 4800];
            c.rec = RecordingState::Ready;
        }
        host.playback(true).unwrap();
        assert_eq!(host.recording_state(), RecordingState::Playing);
        assert!(wait_for(
            || host.recording_state() == RecordingState::Ready,
            3.0
        ));
        host.record_start();
        assert_eq!(host.recording_state(), RecordingState::Recording);
        assert!(
            wait_for(|| host.tap.lock().unwrap().after.len() >= 4800, 3.0),
            "tap delivers samples"
        );
        host.discard_recording();
        assert_eq!(host.recording_state(), RecordingState::Idle);
        assert!(host.tap.lock().unwrap().after.is_empty());
    }
}
