// Application state (Svelte 5 runes). Components read from `app` and call its actions; all host
// communication goes through the Bridge.

import type { Bridge } from "./bridge";
import defaults from "./defaults.json";
import { applySimple, jsonEqual, simpleFromParams } from "./format";
import { DEFAULT_SETTINGS } from "./mock-bridge";
import type {
  CableProgress,
  CableView,
  Endpoint,
  EngineParams,
  HostStatus,
  LatencyReport,
  Preset,
  Settings,
  SimpleControls,
  UiMeters,
  UpdateCheck,
  UpdateInfo,
} from "./types";

export type Dialog =
  null | "settings" | "calibrate" | "hear" | "voice-check" | "save-preset" | "about";

const SILENT_METERS: UiMeters = {
  in_peak_db: -120,
  in_rms_db: -120,
  out_peak_db: -120,
  out_rms_db: -120,
  gate: "muted",
  gate_gain: 0,
  vad: 0,
  comp_gr_db: 0,
  limiter_gr_db: 0,
  deesser_gr_db: 0,
  leveler_db: 0,
  noise_floor_db: -65,
};

/** Params that differ only by trim/bypass/only-my-voice still count as "the preset". */
function presetShape(p: EngineParams): EngineParams {
  return { ...p, input_trim_db: 0, bypass_all: false, voice_id: true };
}

class AppState {
  bridge: Bridge | null = null;
  ready = $state(false);
  error = $state<string | null>(null);
  version = $state("");
  params = $state<EngineParams>(structuredClone(defaults.params) as EngineParams);
  presets = $state<Preset[]>([]);
  settings = $state<Settings>({ ...DEFAULT_SETTINGS });
  devices = $state<Endpoint[]>([]);
  status = $state<HostStatus | null>(null);
  latency = $state<LatencyReport | null>(null);
  /** Latest meter frame. Updated ~30×/s; the orb reads `latestMeters` in its own rAF loop. */
  meters = $state<UiMeters>(SILENT_METERS);
  latestMeters: UiMeters = SILENT_METERS;
  dialog = $state<Dialog>(null);
  toast = $state<string | null>(null);
  /** A newer release the background updater found or installed. */
  update = $state<UpdateInfo | null>(null);
  updateCheck = $state<UpdateCheck>({ checked_at: null, outcome: "never" });
  /** Calibrations applied with the user's voice heard (setup moves on when this changes). */
  calibrations = $state(0);
  /** One-click VB-CABLE install progress; null until the user starts it. */
  cable = $state<CableProgress | null>(null);
  /** VB-CABLE's names: "Resona Microphone" once tidied. */
  cableView = $state<CableView | null>(null);
  /** The microphone to pick in Teams / Zoom / Meet. */
  callMic = $derived<string>(this.cableView?.mic_name ?? "CABLE Output");
  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private pending: EngineParams | null = null;
  private flushing = false;

  simple = $derived<SimpleControls>(simpleFromParams(this.params));
  activePreset = $derived<Preset | undefined>(
    this.presets.find((p) => p.id === this.settings.active_preset),
  );
  modified = $derived<boolean>(
    !!this.activePreset &&
      !jsonEqual(presetShape(this.activePreset.params), presetShape($state.snapshot(this.params))),
  );
  muted = $derived<boolean>(this.status?.manual_mute ?? false);
  bypass = $derived<boolean>(this.params.bypass_all);

  refreshCable() {
    this.bridge
      ?.cableView()
      .then((v) => (this.cableView = v))
      .catch(() => {});
  }

  tidyCable() {
    this.bridge?.tidyCableNow().catch((e) => this.notify(String(e)));
  }

  installCable() {
    this.cable = { phase: "downloading", message: null };
    this.bridge?.installVbCable().catch((e) => {
      this.cable = { phase: "failed", message: String(e) };
    });
  }

  async init(bridge: Bridge) {
    this.bridge = bridge;
    try {
      const s = await bridge.snapshot();
      this.version = s.version;
      this.params = s.params;
      this.presets = s.presets;
      this.settings = s.settings;
      this.devices = s.devices;
      this.status = s.status;
      this.latency = s.latency;
      this.update = s.update ?? null;
      bridge.onMeters((m) => {
        this.latestMeters = m;
        this.meters = m;
      });
      bridge.onStatus((st) => {
        // VB-CABLE came or went (installed outside Resona, say): read its names again.
        if (this.status && st.vb_cable_missing !== this.status.vb_cable_missing)
          this.refreshCable();
        this.status = st;
      });
      bridge.onParams((p, id) => {
        this.params = p;
        this.settings.active_preset = id;
      });
      bridge.onUpdate((u) => (this.update = u));
      bridge.onUpdateCheck((c) => (this.updateCheck = c));
      bridge.onCable((p) => (this.cable = p));
      bridge.onCableView((v) => (this.cableView = v));
      this.refreshCable();
      bridge
        .updateCheckState()
        .then((c) => (this.updateCheck = c))
        .catch(() => {});
      this.ready = true;
    } catch (e) {
      this.error = String(e);
    }
  }

  notify(msg: string) {
    this.toast = msg;
    if (this.toastTimer) clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => (this.toast = null), 3500);
  }

  /** Update params locally at once; coalesce host updates to one in flight. */
  setParams(p: EngineParams) {
    this.params = p;
    this.pending = $state.snapshot(p) as EngineParams;
    void this.flush();
  }

  private async flush() {
    if (this.flushing || !this.bridge) return;
    this.flushing = true;
    try {
      while (this.pending) {
        const p = this.pending;
        this.pending = null;
        await this.bridge.setParams(p);
      }
      this.latency = await this.bridge.latency();
    } catch (e) {
      this.notify(`Couldn't apply settings: ${e}`);
    } finally {
      this.flushing = false;
    }
  }

  setSimple(s: SimpleControls) {
    this.setParams(applySimple($state.snapshot(this.params) as EngineParams, s));
  }

  /** Mutate a copy of the params (Advanced panel). */
  edit(f: (p: EngineParams) => void) {
    const p = $state.snapshot(this.params) as EngineParams;
    f(p);
    this.setParams(p);
  }

  async applyPreset(id: string) {
    if (!this.bridge) return;
    this.params = await this.bridge.applyPreset(id);
    this.settings.active_preset = id;
    this.latency = await this.bridge.latency();
  }

  async savePreset(name: string) {
    if (!this.bridge) return;
    this.presets = await this.bridge.savePreset(name, $state.snapshot(this.params) as EngineParams);
    const p = this.presets.find((x) => x.name === name);
    if (p) this.settings.active_preset = p.id;
    this.notify(`Saved “${name}”`);
  }

  async deletePreset(id: string) {
    if (!this.bridge) return;
    this.presets = await this.bridge.deletePreset(id);
    if (this.settings.active_preset === id) await this.applyPreset("quiet-room");
  }

  async toggleMute() {
    if (!this.bridge) return;
    const m = !this.muted;
    if (this.status) this.status.manual_mute = m;
    await this.bridge.setMute(m);
  }

  async toggleBypass() {
    if (!this.bridge) return;
    const b = !this.bypass;
    this.params.bypass_all = b;
    await this.bridge.setBypass(b);
  }

  async saveSettings(patch: Partial<Settings>) {
    if (!this.bridge) return;
    const next = { ...($state.snapshot(this.settings) as Settings), ...patch };
    this.settings = await this.bridge.saveSettings(next);
  }

  async setCaptureDevice(id: string | null) {
    if (!this.bridge) return;
    await this.bridge.setCaptureDevice(id);
    this.settings.capture_id = id;
  }

  async refreshDevices() {
    if (!this.bridge) return;
    this.devices = await this.bridge.listDevices();
  }
}

export const app = new AppState();
