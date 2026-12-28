// The UI talks to the audio host only through this interface. In the desktop app it is backed by
// Tauri commands and events (tauri-bridge.ts); in a plain browser (dev server, Playwright, the
// website demo) by a simulated host (mock-bridge.ts) so the whole UI can be exercised without audio.

import type {
  CableProgress,
  CableView,
  Endpoint,
  EngineParams,
  HostStatus,
  LatencyReport,
  Preset,
  VoiceReport,
  Settings,
  SimpleControls,
  Snapshot,
  UiMeters,
  UpdateCheck,
  UpdateInfo,
} from "./types";

export type Unlisten = () => void;

export interface Bridge {
  readonly kind: "tauri" | "mock";
  snapshot(): Promise<Snapshot>;
  setParams(p: EngineParams): Promise<void>;
  setSimple(s: SimpleControls): Promise<EngineParams>;
  applyPreset(id: string): Promise<EngineParams>;
  savePreset(name: string, params: EngineParams): Promise<Preset[]>;
  deletePreset(id: string): Promise<Preset[]>;
  setMute(muted: boolean): Promise<void>;
  setBypass(bypass: boolean): Promise<void>;
  startCalibration(skipSpeech: boolean): Promise<void>;
  applyCalibration(): Promise<EngineParams>;
  listDevices(): Promise<Endpoint[]>;
  setCaptureDevice(id: string | null): Promise<void>;
  saveSettings(s: Settings): Promise<Settings>;
  latency(): Promise<LatencyReport>;
  recordStart(): Promise<void>;
  playback(which: "before" | "after"): Promise<void>;
  stopPlayback(): Promise<void>;
  /** Forget the 10 s recording (privacy: kept in memory only while the panel is open). */
  discardRecording(): Promise<void>;
  setMonitor(on: boolean): Promise<void>;
  /** Voice check: record the raw mic and Resona together (up to 30 s; status.recording). */
  voiceCheckStart(): Promise<void>;
  /** End the voice check's take early. */
  voiceCheckFinish(): Promise<void>;
  voiceCheckReport(): Promise<VoiceReport>;
  /** Save the take as WAVs (raw, with Resona) and the report; returns the folder. */
  voiceCheckSave(): Promise<string>;
  openVoiceCheckFolder(path: string): Promise<void>;
  /** Play the raw mic (time-aligned) in the live monitor instead of Resona; the call is unaffected. */
  setMonitorRaw(raw: boolean): Promise<void>;
  /** Forget your voice on every microphone (deletes the voiceprints). */
  forgetVoice(): Promise<void>;
  exportDiagnostics(): Promise<string>;
  openUrl(url: string): Promise<void>;
  /** Start the installed update now (only once `UpdateInfo.ready`). */
  restartForUpdate(): Promise<void>;
  updateCheckState(): Promise<UpdateCheck>;
  /** Download VB-CABLE from vb-audio.com and open VB-Audio's setup (progress: onCable). */
  installVbCable(): Promise<void>;
  onCable(cb: (p: CableProgress) => void): Unlisten;
  /** VB-CABLE's names as Windows has them now. */
  cableView(): Promise<CableView>;
  /** Rename VB-CABLE for Resona now (Windows may ask for permission). */
  tidyCableNow(): Promise<void>;
  onCableView(cb: (v: CableView) => void): Unlisten;
  /** Check GitHub for a newer release now (and install it in the background if found). */
  checkUpdatesNow(): Promise<void>;
  onUpdateCheck(cb: (c: UpdateCheck) => void): Unlisten;
  onMeters(cb: (m: UiMeters) => void): Unlisten;
  onStatus(cb: (s: HostStatus) => void): Unlisten;
  /** Params changed by the host (hotkey, tray, SSID rule). */
  onParams(cb: (p: EngineParams, presetId: string) => void): Unlisten;
  /** A newer release was found or installed (only when "Update automatically" is on). */
  onUpdate(cb: (u: UpdateInfo) => void): Unlisten;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

let cached: Promise<Bridge> | null = null;

export function getBridge(): Promise<Bridge> {
  if (!cached) {
    cached = isTauri()
      ? import("./tauri-bridge").then((m) => m.createTauriBridge())
      : import("./mock-bridge").then((m) => m.createMockBridge());
  }
  return cached;
}
