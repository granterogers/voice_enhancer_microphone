// The tray device picker talks to the host only through this interface, like the main window's
// Bridge: Tauri commands in the desktop app, a simulated set of devices in a plain browser
// (dev server, Playwright, screenshots).

import type { HostStatus, PickerLevels, PickerState, UiMeters } from "./types";
import { isTauri, type Bridge, type Unlisten } from "./bridge";

export interface PickerBridge {
  readonly kind: "tauri" | "mock";
  state(): Promise<PickerState>;
  /** Make a microphone (or Resona's cleaned voice) the Windows default. */
  pickInput(id: string): Promise<PickerState>;
  /** Make speakers or headphones the Windows default. */
  pickOutput(id: string): Promise<PickerState>;
  setVolume(id: string, level: number): Promise<void>;
  setMute(id: string, muted: boolean): Promise<void>;
  /** Size the window to the card (CSS px). */
  fit(height: number): Promise<void>;
  hide(): Promise<void>;
  openMain(): Promise<void>;
  openSoundSettings(): Promise<void>;
  onLevels(cb: (l: PickerLevels) => void): Unlisten;
  /** Resona's live meters (~30/s while the card is open) and gate state. */
  onMeters(cb: (m: UiMeters) => void): Unlisten;
  onStatus(cb: (s: HostStatus) => void): Unlisten;
  /** The picker was shown again (refresh: devices may have changed while it was hidden). */
  onOpened(cb: () => void): Unlisten;
}

let cached: Promise<PickerBridge> | null = null;

export function getPickerBridge(): Promise<PickerBridge> {
  if (!cached)
    cached = isTauri()
      ? tauriPicker()
      : import("./mock-bridge").then((m) => createMockPicker(m.createMockBridge()));
  return cached;
}

async function tauriPicker(): Promise<PickerBridge> {
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const sub = <T>(event: string, cb: (p: T) => void): Unlisten => {
    let un: (() => void) | null = null;
    let dead = false;
    listen<T>(event, (e) => cb(e.payload)).then((u) => {
      if (dead) u();
      else un = u;
    });
    return () => {
      dead = true;
      un?.();
    };
  };
  return {
    kind: "tauri",
    state: () => invoke("picker_state"),
    pickInput: (id) => invoke("pick_input", { id }),
    pickOutput: (id) => invoke("pick_output", { id }),
    setVolume: (id, level) => invoke("set_device_volume", { id, level }),
    setMute: (id, muted) => invoke("set_device_mute", { id, muted }),
    fit: (height) => invoke("picker_fit", { height }),
    hide: () => invoke("picker_hide"),
    openMain: () => invoke("picker_open_main"),
    openSoundSettings: () => invoke("open_url", { url: "ms-settings:sound" }),
    onLevels: (cb) => sub<PickerLevels>("picker-levels", cb),
    onMeters: (cb) => sub<UiMeters>("meters", cb),
    onStatus: (cb) => sub<HostStatus>("status", cb),
    onOpened: (cb) => sub<null>("picker-opened", () => cb()),
  };
}

// ---- Simulated devices (same set and rules as resona_host::picker::DemoDevices) ----

const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

/** `main` supplies the simulated meters and status (the main window's mock host). */
export function createMockPicker(main: Bridge): PickerBridge {
  const vol: Record<string, { level: number; muted: boolean }> = {};
  const v = (id: string) => (vol[id] ??= { level: 0.8, muted: false });
  const s: PickerState = {
    inputs: [
      { id: "cable-out", name: "Resona (cleaned voice)", kind: "resona", is_default: false },
      { id: "mic-headset", name: "Jabra Evolve2 65", kind: "headset", is_default: false },
      { id: "mic-laptop", name: "Realtek(R) Audio", kind: "mic", is_default: false },
      { id: "mic-usb", name: "Shure MV7", kind: "mic", is_default: true },
    ],
    outputs: [
      { id: "spk-headset", name: "Jabra Evolve2 65", kind: "headphones", is_default: false },
      { id: "spk-laptop", name: "Realtek(R) Audio", kind: "speakers", is_default: true },
    ],
    input_volume: null,
    output_volume: null,
  };
  let resonaMic = "mic-usb";
  const refresh = (): PickerState => {
    const def = s.inputs.find((d) => d.is_default)!;
    if (def.kind !== "resona") resonaMic = def.id;
    const mic = s.inputs.find((d) => d.id === resonaMic)!;
    const out = s.outputs.find((d) => d.is_default)!;
    s.input_volume = { device_id: mic.id, device_name: mic.name, ...v(mic.id) };
    s.output_volume = { device_id: out.id, device_name: out.name, ...v(out.id) };
    return clone(s);
  };
  const pick = (list: PickerState["inputs"], id: string) => {
    if (!list.some((d) => d.id === id)) throw new Error("that device isn't available");
    for (const d of list) d.is_default = d.id === id;
  };
  const params = new URLSearchParams(typeof location !== "undefined" ? location.search : "");
  const still = params.get("still") === "1";
  return {
    kind: "mock",
    state: async () => refresh(),
    pickInput: async (id) => (pick(s.inputs, id), refresh()),
    pickOutput: async (id) => (pick(s.outputs, id), refresh()),
    setVolume: async (id, level) => void (v(id).level = Math.min(1, Math.max(0, level))),
    setMute: async (id, muted) => void (v(id).muted = muted),
    fit: async () => {},
    hide: async () => {},
    openMain: async () => {},
    openSoundSettings: async () => {},
    onLevels: (cb) => {
      let t = 0;
      const tick = () => {
        t += 1;
        const speak = still ? 0.5 : 0.35 + 0.3 * Math.abs(Math.sin(t / 4)) * Math.random();
        const out: PickerLevels = {};
        // Only devices that some app has open show a level: Resona's mic, VB-CABLE, the speakers.
        out[resonaMic] = speak;
        out["cable-out"] = speak * 0.8;
        const spk = s.outputs.find((d) => d.is_default)!.id;
        out[spk] = still ? 0.3 : 0.2 * Math.random();
        cb(out);
      };
      tick();
      const h = still ? null : setInterval(tick, 66);
      return () => {
        if (h) clearInterval(h);
      };
    },
    onMeters: (cb) => main.onMeters(cb),
    onStatus: (cb) => main.onStatus(cb),
    onOpened: () => () => {},
  };
}
