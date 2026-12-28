import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Bridge, Unlisten } from "./bridge";
import type {
  CableProgress,
  CableView,
  EngineParams,
  HostStatus,
  UiMeters,
  UpdateCheck,
  UpdateInfo,
} from "./types";

function sub<T>(event: string, cb: (p: T) => void): Unlisten {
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
}

export function createTauriBridge(): Bridge {
  return {
    kind: "tauri",
    snapshot: () => invoke("snapshot"),
    setParams: (params) => invoke("set_params", { params }),
    setSimple: (simple) => invoke("set_simple", { simple }),
    applyPreset: (id) => invoke("apply_preset", { id }),
    savePreset: (name, params) => invoke("save_preset", { name, params }),
    deletePreset: (id) => invoke("delete_preset", { id }),
    setMute: (muted) => invoke("set_mute", { muted }),
    setBypass: (bypass) => invoke("set_bypass", { bypass }),
    startCalibration: (skipSpeech) => invoke("start_calibration", { skipSpeech }),
    applyCalibration: () => invoke("apply_calibration"),
    listDevices: () => invoke("list_devices"),
    setCaptureDevice: (id) => invoke("set_capture_device", { id }),
    saveSettings: (settings) => invoke("save_settings", { settings }),
    latency: () => invoke("latency"),
    recordStart: () => invoke("record_start"),
    playback: (which) => invoke("playback", { which }),
    stopPlayback: () => invoke("stop_playback"),
    discardRecording: () => invoke("discard_recording"),
    setMonitor: (on) => invoke("set_monitor", { on }),
    setMonitorRaw: (raw) => invoke("set_monitor_raw", { raw }),
    forgetVoice: () => invoke("forget_voice"),
    voiceCheckStart: () => invoke("voice_check_start"),
    voiceCheckFinish: () => invoke("voice_check_finish"),
    voiceCheckReport: () => invoke("voice_check_report"),
    voiceCheckSave: () => invoke("voice_check_save"),
    openVoiceCheckFolder: (path) => invoke("open_voice_check_folder", { path }),
    exportDiagnostics: () => invoke("export_diagnostics"),
    openUrl: (url) => invoke("open_url", { url }),
    restartForUpdate: () => invoke("restart_for_update"),
    updateCheckState: () => invoke("update_check_state"),
    installVbCable: () => invoke("install_vb_cable"),
    onCable: (cb) => sub<CableProgress>("vbcable", cb),
    cableView: () => invoke("cable_view"),
    tidyCableNow: () => invoke("tidy_cable_now"),
    onCableView: (cb) => sub<CableView>("cable", cb),
    checkUpdatesNow: () => invoke("check_updates_now"),
    onMeters: (cb) => sub<UiMeters>("meters", cb),
    onStatus: (cb) => sub<HostStatus>("status", cb),
    onParams: (cb) =>
      sub<{ params: EngineParams; preset_id: string }>("params", (p) => cb(p.params, p.preset_id)),
    onUpdate: (cb) => sub<UpdateInfo>("update", cb),
    onUpdateCheck: (cb) => sub<UpdateCheck>("update-check", cb),
  };
}
