// Mirrors of the Rust types the host sends over the Tauri bridge (serde field names).

export type DenoiserKind = "dfn3_ll" | "dfn3" | "rnnoise" | "off";
export type GateState = "open" | "hold" | "ducked" | "muted" | "manual_mute" | "bypassed";
export type CalibrationPhase = "idle" | "silence" | "speech" | "done";

export interface GateParams {
  enabled: boolean;
  open_margin_db: number;
  vad_open: number;
  vad_stay: number;
  confirm_ms: number;
  lookahead_ms: number;
  attack_ms: number;
  hold_ms: number;
  release_ms: number;
  talker_rel_db: number;
  reject_transients: boolean;
}

export interface EqParams {
  mud_enabled: boolean;
  mud_db: number;
  mud_hz: number;
  mud_q: number;
  boxy_enabled: boolean;
  boxy_db: number;
  boxy_hz: number;
  boxy_q: number;
  warmth_enabled: boolean;
  warmth_db: number;
  warmth_hz: number;
  presence_enabled: boolean;
  presence_db: number;
  presence_hz: number;
  presence_q: number;
  air_enabled: boolean;
  air_db: number;
  air_hz: number;
}

export interface CompParams {
  enabled: boolean;
  threshold_db: number;
  ratio: number;
  attack_ms: number;
  release_ms: number;
  knee_db: number;
}

export interface EngineParams {
  input_trim_db: number;
  hp_enabled: boolean;
  hp_hz: number;
  denoiser: DenoiserKind;
  denoise_enabled: boolean;
  atten_limit_db: number;
  gate: GateParams;
  expander_enabled: boolean;
  dehiss_enabled: boolean;
  dehiss_db: number;
  eq: EqParams;
  deesser_enabled: boolean;
  deesser_max_db: number;
  comp: CompParams;
  sat_enabled: boolean;
  sat_wet: number;
  exciter_db: number;
  leveler_enabled: boolean;
  leveler_target_db: number;
  leveler_range_db: number;
  limiter_enabled: boolean;
  limiter_ceiling_db: number;
  bypass_all: boolean;
  /** Only my voice: keep voices that aren't yours out (needs your voice learned on this mic). */
  voice_id: boolean;
  chain_version: number;
}

/** The four Simple-view controls, each 0..1. */
export interface SimpleControls {
  noise_removal: number;
  sensitivity: number;
  richness: number;
  loudness: number;
}

export interface Preset {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  params: EngineParams;
}

/** ~30 Hz UI meter frame (already in dB; peaks held over the frame). */
export interface UiMeters {
  in_peak_db: number;
  in_rms_db: number;
  out_peak_db: number;
  out_rms_db: number;
  gate: GateState;
  gate_gain: number;
  vad: number;
  comp_gr_db: number;
  limiter_gr_db: number;
  deesser_gr_db: number;
  leveler_db: number;
  noise_floor_db: number;
}

export interface LatencyReport {
  denoiser_ms: number;
  pipeline_ms: number;
  gate_lookahead_ms: number;
  limiter_ms: number;
  engine_total_ms: number;
}

export interface Endpoint {
  id: string;
  name: string;
  is_default: boolean;
  is_headphones: boolean;
}

export interface LiveSession {
  pid: number;
  app: string;
  active: boolean;
}

/** ~1 Hz host status. */
export interface HostStatus {
  running: boolean;
  backend: string;
  error: string | null;
  vb_cable_missing: boolean;
  capture_name: string;
  render_name: string;
  idle: boolean;
  live_in: LiveSession[];
  cpu_load: number;
  latency_ms: number;
  io_latency_ms: number;
  late_blocks: number;
  blocks: number;
  manual_mute: boolean;
  calibration: CalibrationPhase;
  calib_floor_db: number | null;
  calib_suggested_trim_db: number | null;
  calib_talker_db: number | null;
  /** Progress through the current calibration step, 0..1 (0 while waiting for the first word). */
  calib_progress: number;
  ml_decision: string;
  denoiser: DenoiserKind;
  rebuilding: boolean;
  ssid: string | null;
  recording: RecordingState;
  monitor: boolean;
  /** The live monitor plays the raw mic (lined up in time); the call still hears Resona. */
  monitor_raw: boolean;
  /** The playback device the live monitor is using ("" when off or none is available). */
  monitor_device: string;
  listen_as: ListenAs;
  monitor_delay_ms: number;
  /** Roughly how long after you speak you hear it in the monitor. */
  monitor_latency_ms: number;
  /** The mic has sent only digital silence for a few seconds (Windows privacy block, muted). */
  mic_silent: boolean;
  voice_id: VoiceIdStatus;
}

/** "Only my voice": Resona knows how you sound and keeps other voices out of your call. */
export interface VoiceIdStatus {
  /** The speaker model loaded (false only if it failed). */
  available: boolean;
  /** Your voice is known on the current microphone. */
  learned: boolean;
  /** Seconds of your speech it was learned from. */
  learned_secs: number;
  /** Learned on another microphone, not this one. */
  learned_elsewhere: boolean;
  /** Right now: another voice is being kept out ("other"), it's you ("me"), or "unknown". */
  verdict: "unknown" | "me" | "other";
  /** The last attempt to learn your voice, and a counter that changes with each attempt. */
  last_result: "" | "learned" | "too_short";
  result_gen: number;
}

/** How "Hear yourself" sounds: Resona's own output, or a simulation of a caller's end. */
export type ListenAs = "direct" | "call" | "weak_call" | "phone";

export type RecordingState = "idle" | "recording" | "ready" | "playing";

export interface SsidRule {
  ssid: string;
  preset_id: string;
}

export interface Settings {
  onboarded: boolean;
  advanced: boolean;
  capture_id: string | null;
  active_preset: string;
  hotkey_mute: string;
  hotkey_bypass: string;
  autostart: boolean;
  start_minimized: boolean;
  close_to_tray: boolean;
  ssid_rules: SsidRule[];
  auto_update: boolean;
  suggest_speaker_mode: boolean;
  listen_as: ListenAs;
  monitor_delay_ms: number;
  /** Keep VB-CABLE named "Resona Microphone", with its extra 16-channel device off. */
  tidy_cable: boolean;
}

/** VB-CABLE as Windows lists it, and whether Resona has renamed it. */
export interface CableView {
  installed: boolean;
  /** Renamed "Resona Microphone" / "Resona Internal", 16-channel device off. */
  tidy: boolean;
  /** Renaming needs Windows' permission (one admin prompt): offer a button. */
  needs_admin: boolean;
  busy: boolean;
  /** What call apps call Resona's microphone. */
  mic_name: string;
  error: string | null;
}

/** A newer release: `ready` once it has been installed and takes effect at the next start. */
/** One-click VB-CABLE install progress (VB-Audio's own setup does the installing). */
export interface CableProgress {
  phase: "downloading" | "installer" | "finished" | "declined" | "failed";
  message: string | null;
}

/** The background updater's latest check (Settings → Update automatically). */
export interface UpdateCheck {
  /** Unix seconds the last check finished; null before the first. */
  checked_at: number | null;
  outcome: "never" | "checking" | "up_to_date" | "found" | "failed";
}

export interface UpdateInfo {
  version: string;
  ready: boolean;
}

/** Everything the UI needs at start-up. */
export interface Snapshot {
  version: string;
  params: EngineParams;
  presets: Preset[];
  settings: Settings;
  devices: Endpoint[];
  status: HostStatus;
  latency: LatencyReport;
  update: UpdateInfo | null;
}

// ---- Voice check (mirrors resona_engine::voicecheck) ----

/** Four regions of the voice spectrum relative to 600 Hz–2 kHz (dB). */
export interface Tone {
  body: number;
  mud: number;
  presence: number;
  air: number;
}

export interface Finding {
  level: "good" | "warn" | "bad";
  area: "mic" | "resona";
  title: string;
  detail: string;
}

export interface VoiceReport {
  seconds: number;
  speech_seconds: number;
  speech_dbfs: number;
  noise_dbfs: number;
  snr_db: number;
  clipped_pct: number;
  bandwidth_hz: number;
  tone: Tone;
  tone_change: Tone;
  voice_damage_db: number;
  words_cut_pct: number;
  residue_dbfs: number;
  dropouts: number;
  mic_score: number;
  resona_score: number;
  findings: Finding[];
  /** Slider positions that address what the check found (null: nothing to change). */
  suggest: { noise_removal: number; richness: number; why: string[] } | null;
}

// ---- Devices card (mirrors resona_host::picker) ----

export type DeviceKind = "resona" | "mic" | "headset" | "speakers" | "headphones";

export interface PickerDevice {
  id: string;
  /** Short hardware name ("Shure MV7"), or "Resona (cleaned voice)" for VB-CABLE's output. */
  name: string;
  kind: DeviceKind;
  /** The current Windows default for this direction. */
  is_default: boolean;
}

export interface VolumeState {
  device_id: string;
  device_name: string;
  /** Windows' own volume scalar, 0..1. */
  level: number;
  muted: boolean;
}

export interface PickerState {
  inputs: PickerDevice[];
  outputs: PickerDevice[];
  /** The real microphone's volume (never VB-CABLE's). */
  input_volume: VolumeState | null;
  output_volume: VolumeState | null;
}

/** Device id → current peak level 0..1 (Windows only meters devices some app has open). */
export type PickerLevels = Record<string, number>;
