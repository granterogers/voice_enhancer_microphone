// A simulated audio host for the browser: dev server, Playwright, website demo.
// URL parameters (for tests and screenshots):
//   ?state=open|hold|ducked|muted|manual_mute|bypassed  freeze the meters in one gate state
//   ?onboarded=0                                        start in onboarding
//   ?advanced=1                                         open the Advanced panel
//   ?cable=0                                            simulate VB-CABLE missing
//   ?idle=1                                             no app is reading the mic
//   ?micsilent=1                                        the mic sends pure silence (privacy block)
//   ?long=1                                             very long device/network names and paths

import type { Bridge, Unlisten } from "./bridge";
import defaults from "./defaults.json";
import { applySimple, simpleFromParams } from "./format";
import type {
  CableProgress,
  CableView,
  Endpoint,
  EngineParams,
  GateState,
  HostStatus,
  LatencyReport,
  Preset,
  Settings,
  Snapshot,
  UiMeters,
  UpdateCheck,
  UpdateInfo,
  VoiceReport,
} from "./types";

const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

export const DEFAULT_SETTINGS: Settings = {
  onboarded: true,
  advanced: false,
  capture_id: null,
  active_preset: "quiet-room",
  hotkey_mute: "Ctrl+Alt+M",
  hotkey_bypass: "Ctrl+Alt+B",
  autostart: true,
  start_minimized: false,
  close_to_tray: true,
  ssid_rules: [],
  auto_update: true,
  listen_as: "direct",
  monitor_delay_ms: 0,
  suggest_speaker_mode: true,
  tidy_cable: true,
};

const LONG =
  typeof location !== "undefined" && new URLSearchParams(location.search).get("long") === "1";

const DEVICES: Endpoint[] = [
  ...(LONG
    ? [
        {
          id: "{mic-long}",
          name: "Headset Microphone (Jabra Evolve2 65 Hands-Free AG Audio with a very long driver name)",
          is_default: false,
          is_headphones: true,
        },
      ]
    : []),
  { id: "{mic-1}", name: "Microphone (Shure MV7)", is_default: true, is_headphones: false },
  {
    id: "{mic-2}",
    name: "Headset Microphone (Jabra Evolve2 65)",
    is_default: false,
    is_headphones: true,
  },
  {
    id: "{mic-3}",
    name: "Microphone Array (Realtek Audio)",
    is_default: false,
    is_headphones: false,
  },
];

/** Deterministic pseudo-speech envelope: phrases of 1.2–2.6 s separated by 0.8–3 s pauses. */
export function speechEnvelope(t: number): number {
  const cycle = 5.2;
  const k = Math.floor(t / cycle);
  const ph = t - k * cycle;
  const len = 1.2 + ((k * 0.37) % 1.4);
  if (ph > len) return 0;
  const syl = Math.abs(Math.sin((Math.PI * ph) / 0.19)) ** 0.6;
  const fade = Math.min(1, ph / 0.03, (len - ph) / 0.08);
  return syl * fade;
}

/** Gate state machine with the engine's default timings (hold 250 ms + 60 ms fade, then silent). */
export class MockGate {
  state: GateState = "muted";
  private since = 0;
  step(t: number, speaking: boolean): GateState {
    if (speaking) {
      this.state = "open";
      this.since = t;
    } else if (this.state === "open" || this.state === "hold") {
      this.state = t - this.since < 0.31 ? "hold" : "muted";
    }
    return this.state;
  }
}

export function createMockBridge(): Bridge {
  const q = new URLSearchParams(typeof location !== "undefined" ? location.search : "");
  const frozen = q.get("state") as GateState | null;
  let presets: Preset[] = clone(defaults.presets as Preset[]);
  let params: EngineParams = clone(defaults.params as EngineParams);
  let settings: Settings = {
    ...DEFAULT_SETTINGS,
    onboarded: q.get("onboarded") !== "0",
    advanced: q.get("advanced") === "1",
    // ?preset=speaker&mic={mic-2}: Speaker mode left on with a headset ("Turn it off").
    ...(q.get("preset") ? { active_preset: q.get("preset")! } : {}),
    ...(q.get("mic") ? { capture_id: q.get("mic")! } : {}),
  };
  let muted = frozen === "manual_mute";
  let bypass = frozen === "bypassed";
  let monitor = false;
  let monitorRaw = false;
  // ?voice=0: your voice isn't learned yet; ?voice=elsewhere: learned on another mic only;
  // ?voice=other: another voice is being kept out right now.
  const voiceQ = q.get("voice");
  let voiceLearned = voiceQ !== "0" && voiceQ !== "elsewhere";
  let voiceElsewhere = voiceQ === "elsewhere";
  let voiceResult: HostStatus["voice_id"]["last_result"] = "";
  let voiceGen = 0;
  let takes = 0;
  let recording: HostStatus["recording"] = "idle";
  let calib: HostStatus["calibration"] = "idle";
  let calibProgress = 0;
  // ?calibsilent=1: the user never speaks during calibration ("didn't hear you").
  const calibUnheard = q.get("calibsilent") === "1";
  let cableMissing = q.get("cable") === "0";
  const cableCbs = new Set<(p: CableProgress) => void>();
  // ?cabletidy=0: VB-CABLE still has its own names and renaming needs Windows' permission.
  let cableTidy = q.get("cabletidy") !== "0";
  let cableNeedsAdmin = !cableTidy;
  let cableBusy = false;
  const cableViewCbs = new Set<(v: CableView) => void>();
  const cableView = (): CableView => ({
    installed: !cableMissing,
    tidy: !cableMissing && cableTidy,
    needs_admin: !cableMissing && cableNeedsAdmin && !cableTidy,
    busy: cableBusy,
    mic_name: !cableMissing && cableTidy ? "Resona Microphone" : "CABLE Output",
    error: null,
  });
  const pushCable = () => cableViewCbs.forEach((cb) => cb(cableView()));
  const setCableTidy = async (on: boolean) => {
    cableBusy = true;
    pushCable();
    await wait(600);
    cableTidy = on;
    cableNeedsAdmin = false;
    cableBusy = false;
    pushCable();
    pushStatus();
  };
  // ?cablefail=1: the download check fails (shows the fallback link).
  const cableFail = q.get("cablefail") === "1";
  const idle = q.get("idle") === "1";
  const micSilent = q.get("micsilent") === "1";
  // ?update=0.9.0 (found, not installed) or ?update=0.9.0-ready (installed, restart pending).
  const updateQ = q.get("update");
  const update: UpdateInfo | null = updateQ
    ? { version: updateQ.replace(/-ready$/, ""), ready: updateQ.endsWith("-ready") }
    : null;
  const meterCbs = new Set<(m: UiMeters) => void>();
  const checkCbs = new Set<(c: UpdateCheck) => void>();
  let lastCheck: UpdateCheck = {
    checked_at: Math.floor(Date.now() / 1000) - 25 * 60,
    outcome: "up_to_date",
  };
  const statusCbs = new Set<(s: HostStatus) => void>();
  const paramCbs = new Set<(p: EngineParams, id: string) => void>();
  const gate = new MockGate();
  const t0 = performance.now();

  const latency = (): LatencyReport => {
    const den = params.denoiser === "dfn3" ? 30 : 10;
    const look = params.gate.lookahead_ms;
    return {
      denoiser_ms: params.denoiser === "off" ? 0 : den,
      pipeline_ms: params.denoiser === "off" ? 0 : 10,
      gate_lookahead_ms: look,
      limiter_ms: 1.5,
      engine_total_ms: (params.denoiser === "off" ? 0 : den + 10) + look + 1.5 + 0.33,
    };
  };

  const status = (): HostStatus => ({
    running: true,
    backend: "demo",
    error: null,
    vb_cable_missing: cableMissing,
    capture_name: DEVICES.find((d) => d.id === settings.capture_id)?.name ?? DEVICES[0]!.name,
    render_name: cableMissing
      ? ""
      : `${cableTidy ? "Resona Internal" : "CABLE Input"} (VB-Audio Virtual Cable)`,
    idle,
    live_in: idle ? [] : [{ pid: 4242, app: "Microsoft Teams", active: true }],
    cpu_load: params.denoiser === "dfn3" ? 0.31 : params.denoiser === "rnnoise" ? 0.03 : 0.24,
    latency_ms: latency().engine_total_ms,
    io_latency_ms: 10,
    late_blocks: 0,
    blocks: Math.round((performance.now() - t0) / 10),
    manual_mute: muted,
    calibration: calib,
    calib_floor_db: calib === "done" ? -62.4 : null,
    calib_suggested_trim_db: calib === "done" ? 3.5 : null,
    calib_talker_db: calib === "done" && !calibUnheard ? -23.1 : null,
    calib_progress: calibProgress,
    ml_decision: "worker (inline p99 5.8 ms > 3 ms)",
    denoiser: params.denoiser,
    rebuilding: false,
    ssid: LONG ? "Some-Company-Guest-Network-5GHz-Building-B-Floor-3-East-Wing" : "Home-5G",
    recording,
    monitor,
    monitor_raw: monitorRaw,
    monitor_device: monitor
      ? LONG
        ? "Headphones (Jabra Evolve2 65 Stereo Hands-Free AG Audio with a very long name)"
        : "Headphones (Jabra Evolve2 65)"
      : "",
    listen_as: settings.listen_as,
    monitor_delay_ms: settings.monitor_delay_ms,
    monitor_latency_ms:
      42 +
      { direct: 0, call: 26.5, weak_call: 26.5, phone: 1 }[settings.listen_as] +
      settings.monitor_delay_ms,
    mic_silent: micSilent,
    voice_id: {
      available: true,
      learned: voiceLearned,
      learned_secs: voiceLearned ? 9.5 : 0,
      learned_elsewhere: voiceElsewhere,
      verdict: !voiceLearned || !params.voice_id ? "unknown" : voiceQ === "other" ? "other" : "me",
      last_result: voiceResult,
      result_gen: voiceGen,
    },
  });

  const meters = (): UiMeters => {
    const t = (performance.now() - t0) / 1000;
    const env = frozen
      ? frozen === "open" || frozen === "hold" || frozen === "bypassed"
        ? 0.8
        : 0
      : speechEnvelope(t);
    const noise = 0.004 + 0.002 * Math.sin(t * 7.3);
    const inLin = Math.max(noise * 4, env * 0.18);
    const g: GateState = frozen
      ? frozen
      : muted
        ? "manual_mute"
        : bypass
          ? "bypassed"
          : gate.step(t, env > 0.05);
    const gateGain = g === "open" || g === "hold" || g === "bypassed" ? 1 : 0;
    const outLin = bypass ? inLin : env * 0.25 * gateGain;
    const db = (v: number) => (v > 1e-6 ? 20 * Math.log10(v) : -120);
    return {
      in_peak_db: micSilent ? -120 : db(inLin * 1.9),
      in_rms_db: micSilent ? -120 : db(inLin),
      out_peak_db: db(outLin * 1.7),
      out_rms_db: db(outLin),
      gate: g,
      gate_gain: gateGain,
      vad: env > 0.05 ? 0.92 : 0.04,
      comp_gr_db: env * 4.5,
      limiter_gr_db: env > 0.95 ? 0.6 : 0,
      deesser_gr_db: env * 1.2,
      leveler_db: 2.4,
      noise_floor_db: -63.5,
    };
  };

  let meterTimer: ReturnType<typeof setInterval> | null = null;
  let statusTimer: ReturnType<typeof setInterval> | null = null;
  const ensureTimers = () => {
    meterTimer ??= setInterval(() => {
      const m = meters();
      meterCbs.forEach((cb) => cb(m));
    }, 33);
    statusTimer ??= setInterval(() => {
      const s = status();
      statusCbs.forEach((cb) => cb(s));
    }, 1000);
  };
  const pushStatus = () => {
    const s = status();
    statusCbs.forEach((cb) => cb(s));
  };
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const learnVoice = () => {
    voiceLearned = true;
    voiceElsewhere = false;
    voiceResult = "learned";
    voiceGen += 1;
  };

  return {
    kind: "mock",
    async snapshot(): Promise<Snapshot> {
      return {
        version: defaults.version,
        params: clone(params),
        presets: clone(presets),
        settings: clone(settings),
        devices: clone(DEVICES),
        status: status(),
        latency: latency(),
        update,
      };
    },
    async setParams(p) {
      params = clone(p);
      bypass = p.bypass_all;
    },
    async setSimple(s) {
      params = applySimple(params, s);
      return clone(params);
    },
    async applyPreset(id) {
      const pr = presets.find((x) => x.id === id);
      if (!pr) throw new Error(`unknown preset ${id}`);
      params = { ...clone(pr.params), input_trim_db: params.input_trim_db };
      settings.active_preset = id;
      return clone(params);
    },
    async savePreset(name, p) {
      const id =
        "user-" +
        name
          .toLowerCase()
          .replace(/[^a-z0-9]+/g, "-")
          .replace(/^-|-$/g, "");
      presets = presets.filter((x) => x.id !== id);
      presets.push({ id, name, description: "Your preset", builtin: false, params: clone(p) });
      settings.active_preset = id;
      return clone(presets);
    },
    async deletePreset(id) {
      presets = presets.filter((x) => x.builtin || x.id !== id);
      return clone(presets);
    },
    async setMute(m) {
      muted = m;
      pushStatus();
    },
    async setBypass(b) {
      bypass = b;
      params.bypass_all = b;
    },
    async startCalibration(skipSpeech) {
      // Same shape as the engine: 3 s quiet, then from the first word until you stop talking.
      const step = async (phase: HostStatus["calibration"], ms: number) => {
        calib = phase;
        for (let t = 0; t <= ms; t += 200) {
          calibProgress = Math.min(1, t / ms);
          pushStatus();
          await wait(200);
        }
      };
      await step("silence", 3000);
      if (!skipSpeech) {
        calib = "speech";
        calibProgress = 0;
        pushStatus();
        await wait(calibUnheard ? 1500 : 800); // waiting for the first word
        if (!calibUnheard) {
          await step("speech", 4000);
          learnVoice();
        }
      }
      calibProgress = calibUnheard ? 0 : 1;
      calib = "done";
      pushStatus();
    },
    async applyCalibration() {
      params.input_trim_db = calibUnheard ? 0 : 3.5;
      calib = "idle";
      return clone(params);
    },
    async listDevices() {
      return clone(DEVICES);
    },
    async setCaptureDevice(id) {
      settings.capture_id = id;
    },
    async saveSettings(s) {
      const tidyChanged = s.tidy_cable !== settings.tidy_cable;
      settings = clone(s);
      if (tidyChanged && !cableMissing) void setCableTidy(settings.tidy_cable);
      pushStatus();
      return clone(settings);
    },
    async latency() {
      return latency();
    },
    async recordStart() {
      recording = "recording";
      pushStatus();
      await wait(10_000);
      recording = "ready";
      pushStatus();
    },
    async playback() {
      recording = "playing";
      pushStatus();
      await wait(10_000);
      if (recording === "playing") recording = "ready";
      pushStatus();
    },
    async stopPlayback() {
      recording = recording === "idle" ? "idle" : "ready";
      pushStatus();
    },
    async voiceCheckStart() {
      recording = "recording";
      pushStatus();
      const me = ++takes;
      await wait(30_000);
      if (me === takes && recording === "recording") {
        recording = "ready";
        learnVoice();
        pushStatus();
      }
    },
    async voiceCheckFinish() {
      if (recording === "recording") {
        recording = "ready";
        learnVoice();
      }
      pushStatus();
    },
    async voiceCheckReport() {
      await wait(300);
      return mockVoiceReport(simpleFromParams(params));
    },
    async voiceCheckSave() {
      return LONG
        ? "C:\\Users\\someone-with-a-very-long-name\\OneDrive - Some Company Ltd\\Documents\\Resona\\Voice check 12"
        : "C:\\Users\\you\\Documents\\Resona\\Voice check 1";
    },
    async openVoiceCheckFolder() {},
    async discardRecording() {
      recording = "idle";
      pushStatus();
    },
    async setMonitor(on) {
      monitor = on;
      pushStatus();
    },
    async setMonitorRaw(raw) {
      monitorRaw = raw;
      pushStatus();
    },
    async forgetVoice() {
      voiceLearned = false;
      voiceElsewhere = false;
      voiceResult = "";
      pushStatus();
    },
    async exportDiagnostics() {
      return LONG
        ? "C:\\Users\\a.very.long.windows.account.name\\OneDrive - Some Company Name\\Downloads\\resona-diagnostics-2026-12-14T09-30-00.json"
        : "C:\\Users\\you\\Desktop\\resona-diagnostics.json";
    },
    async openUrl(url) {
      window.open(url, "_blank", "noopener");
    },
    async restartForUpdate() {
      location.reload();
    },
    async installVbCable() {
      const say = (phase: CableProgress["phase"], message: string | null = null) =>
        cableCbs.forEach((cb) => cb({ phase, message }));
      say("downloading");
      await wait(500);
      if (cableFail) {
        say("failed", "the download from vb-audio.com isn't the expected VB-CABLE pack");
        return;
      }
      say("installer");
      await wait(900);
      cableMissing = false;
      cableTidy = false;
      say("finished");
      pushStatus();
      if (settings.tidy_cable) await setCableTidy(true);
    },
    onCable(cb): Unlisten {
      cableCbs.add(cb);
      return () => cableCbs.delete(cb);
    },
    async cableView() {
      return cableView();
    },
    async tidyCableNow() {
      await setCableTidy(true);
    },
    onCableView(cb): Unlisten {
      cableViewCbs.add(cb);
      return () => cableViewCbs.delete(cb);
    },
    async updateCheckState() {
      return { ...lastCheck };
    },
    async checkUpdatesNow() {
      lastCheck = { checked_at: lastCheck.checked_at, outcome: "checking" };
      checkCbs.forEach((cb) => cb({ ...lastCheck }));
      await wait(600);
      lastCheck = { checked_at: Math.floor(Date.now() / 1000), outcome: "up_to_date" };
      checkCbs.forEach((cb) => cb({ ...lastCheck }));
    },
    onUpdateCheck(cb): Unlisten {
      checkCbs.add(cb);
      return () => checkCbs.delete(cb);
    },
    onMeters(cb): Unlisten {
      meterCbs.add(cb);
      ensureTimers();
      return () => meterCbs.delete(cb);
    },
    onStatus(cb): Unlisten {
      statusCbs.add(cb);
      ensureTimers();
      return () => statusCbs.delete(cb);
    },
    onParams(cb): Unlisten {
      paramCbs.add(cb);
      return () => paramCbs.delete(cb);
    },
    onUpdate(): Unlisten {
      return () => {};
    },
  };
}

/**
 * A plausible voice check for the browser demo: at the default noise removal the voice is a
 * little watery and the check suggests turning it down; once it's down, Resona keeps the voice
 * intact.
 * `?vcmic=bt`: a Bluetooth headset in call mode.
 */
function mockVoiceReport(s: { noise_removal: number; richness: number }): VoiceReport {
  const bt = new URLSearchParams(typeof location !== "undefined" ? location.search : "").get(
    "vcmic",
  );
  const watery = s.noise_removal > 0.5;
  const bandwidth = bt ? 3_700 : 17_400;
  const findings: VoiceReport["findings"] = [
    bt
      ? {
          level: "bad",
          area: "mic",
          title: "Your mic sounds like a phone line",
          detail:
            "It only carries sound up to 3.7 kHz. That's a Bluetooth headset in call mode or a very basic mic, and it's the main reason a voice sounds thin and muffled: what the mic never picked up can't be put back. A wired or USB mic (or the headset's cable) will sound far richer.",
        }
      : {
          level: "good",
          area: "mic",
          title: "Full range",
          detail: "Your mic carries your voice up to 17 kHz.",
        },
    {
      level: "warn",
      area: "mic",
      title: "Some background noise",
      detail: "The room is 22 dB quieter than your voice. Resona handles this.",
    },
  ];
  if (watery)
    findings.push({
      level: "warn",
      area: "resona",
      title: "Noise removal is changing your voice",
      detail:
        "Your voice moves by 3.9 dB from moment to moment where it should only get cleaner: the watery, underwater sound. Less noise removal keeps more of your real voice; the gate still makes the pauses silent.",
    });
  findings.push({
    level: "good",
    area: "resona",
    title: "Silent between words",
    detail: "Your call hears nothing at all while you're not talking.",
  });
  if (!watery)
    findings.push({
      level: "good",
      area: "resona",
      title: "Your voice comes through intact",
      detail:
        "Resona cleans the noise without changing how you sound, apart from the warmth you chose.",
    });
  return {
    seconds: 24.6,
    speech_seconds: 14.2,
    speech_dbfs: -27.4,
    noise_dbfs: -49.6,
    snr_db: 22.2,
    clipped_pct: 0,
    bandwidth_hz: bandwidth,
    tone: { body: -4.1, mud: 0.8, presence: -6.5, air: -15.2 },
    tone_change: { body: 2.6, mud: -0.4, presence: watery ? -2.2 : 0.6, air: watery ? -3.1 : -0.8 },
    voice_damage_db: watery ? 3.9 : 1.7,
    words_cut_pct: 0.8,
    residue_dbfs: -120,
    dropouts: 0,
    mic_score: bt ? 45 : 90,
    resona_score: watery ? 85 : 100,
    findings,
    suggest: watery
      ? {
          noise_removal: Math.max(0.3, s.noise_removal - 0.15),
          richness: s.richness,
          why: ["less noise removal: it was changing your voice"],
        }
      : null,
  };
}
