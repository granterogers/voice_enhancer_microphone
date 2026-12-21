// Pure helpers shared by components (unit-tested in format.test.ts).

import type { EngineParams, GateState, SimpleControls } from "./types";

export const METER_MIN_DB = -60;

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}

/** dB → 0..1 meter position on a [-60, 0] dB scale. */
export function meterPos(db: number, minDb = METER_MIN_DB): number {
  if (!Number.isFinite(db)) return 0;
  return clamp((db - minDb) / -minDb, 0, 1);
}

/** "−18.0 dB" with a real minus sign; "−∞" below −119 dB. */
export function fmtDb(db: number | null | undefined, digits = 1, unit = "dB"): string {
  if (db == null || Number.isNaN(db)) return "—";
  if (db <= -119) return `−∞ ${unit}`.trim();
  const s = Math.abs(db).toFixed(digits);
  const sign = db < 0 && Number(s) !== 0 ? "−" : db > 0 && Number(s) !== 0 ? "+" : "";
  return `${sign}${s} ${unit}`.trim();
}

export function fmtMs(ms: number, digits = 1): string {
  if (!Number.isFinite(ms)) return "—";
  return `${ms.toFixed(digits)} ms`;
}

export function fmtPct(v: number, digits = 0): string {
  if (!Number.isFinite(v)) return "—";
  return `${(v * 100).toFixed(digits)} %`;
}

export function fmtHz(hz: number): string {
  if (!Number.isFinite(hz)) return "—";
  return hz >= 1000
    ? `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)} kHz`
    : `${Math.round(hz)} Hz`;
}

/** Plain-language label for each gate state (never colour alone). */
export function gateLabel(state: GateState, idle = false): string {
  if (idle && state !== "manual_mute") return "Standing by";
  switch (state) {
    case "open":
      return "Live";
    case "hold":
      return "Live";
    case "ducked":
      return "Listening…";
    case "muted":
      return "Auto-muted";
    case "manual_mute":
      return "Muted";
    case "bypassed":
      return "Bypassed";
  }
}

/** Short sub-label under the state name. */
export function gateHint(state: GateState, idle = false, hotkey = "Ctrl+Alt+M"): string {
  if (idle && state !== "manual_mute") return "No app is using the Resona mic";
  switch (state) {
    case "open":
    case "hold":
      return "Your voice is going out";
    case "ducked":
      return "Background quietened";
    case "muted":
      return "Silence is being sent";
    case "manual_mute":
      return `Press ${hotkey} to unmute`;
    case "bypassed":
      return "You're hearing the raw mic";
  }
}

// --- Simple controls (must match EngineParams::simple / apply_simple in params.rs) ---

export function simpleFromParams(p: EngineParams): SimpleControls {
  return {
    noise_removal: Math.cbrt(clamp((p.atten_limit_db - 10) / 90, 0, 1)),
    sensitivity: clamp((0.8 - p.gate.vad_open) / 0.4, 0, 1),
    richness: clamp((p.eq.warmth_db - 1) / 5, 0, 1),
    loudness: clamp((p.leveler_target_db + 24) / 12, 0, 1),
  };
}

export function applySimple(p: EngineParams, s: SimpleControls): EngineParams {
  const c = (v: number) => (Number.isFinite(v) ? clamp(v, 0, 1) : 0.5);
  const n = { ...p, gate: { ...p.gate }, eq: { ...p.eq }, comp: { ...p.comp } };
  const nr = c(s.noise_removal);
  const se = c(s.sensitivity);
  const ri = c(s.richness);
  const lo = c(s.loudness);
  // Cubic, so the useful 12–40 dB sit across the middle; all the way up = no limit (100 dB).
  n.atten_limit_db = 10 + 90 * nr ** 3;
  // Sensitivity: how sure the voice detector must be before the mic opens (0.8 … 0.4).
  n.gate.vad_open = 0.8 - 0.4 * se;
  n.gate.vad_stay = Math.max(n.gate.vad_open - 0.25, 0.1);
  // Richness is body and warmth with only a little presence: turning it up never adds hiss.
  n.eq.warmth_db = 1 + 5 * ri;
  n.eq.presence_db = 1 + 2 * ri;
  if (n.sat_enabled) n.sat_wet = 0.1 + 0.2 * ri;
  n.leveler_target_db = -24 + 12 * lo;
  return n;
}

/** Words for a 0..1 slider value ("Gentle" … "Maximum"). */
export function amountWord(v: number): string {
  if (v < 0.2) return "Gentle";
  if (v < 0.45) return "Moderate";
  if (v < 0.7) return "Strong";
  if (v < 0.9) return "Very strong";
  return "Maximum";
}

/** Human list: ["Teams"] → "Teams", ["Teams","Zoom"] → "Teams and Zoom", 3+ → "Teams, Zoom and 1 more". */
export function joinApps(apps: string[]): string {
  const u = [...new Set(apps)];
  if (u.length === 0) return "";
  if (u.length === 1) return u[0]!;
  if (u.length === 2) return `${u[0]} and ${u[1]}`;
  return `${u[0]}, ${u[1]} and ${u.length - 2} more`;
}

/** Deep-equal on plain JSON values (params comparison for the "modified" marker). */
export function jsonEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a === "number" && typeof b === "number") return Math.abs(a - b) < 1e-4;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  const ka = Object.keys(a as object);
  const kb = Object.keys(b as object);
  if (ka.length !== kb.length) return false;
  return ka.every((k) =>
    jsonEqual((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]),
  );
}

/** Validate a hotkey accelerator string ("Ctrl+Alt+M"). */
export function isValidHotkey(s: string): boolean {
  const parts = s.split("+").map((p) => p.trim());
  if (parts.length < 2) return false;
  const mods = new Set(["Ctrl", "Alt", "Shift", "Super", "CmdOrCtrl"]);
  const key = parts[parts.length - 1]!;
  const ms = parts.slice(0, -1);
  if (!ms.every((m) => mods.has(m)) || new Set(ms).size !== ms.length) return false;
  return /^([A-Z0-9]|F([1-9]|1[0-9]|2[0-4])|Space|Pause|ScrollLock)$/.test(key);
}

/** Build an accelerator from a KeyboardEvent, or null if only modifiers are down. */
export function hotkeyFromEvent(e: {
  key: string;
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}): string | null {
  let key: string | null = null;
  if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
  else if (/^Digit[0-9]$/.test(e.code)) key = e.code.slice(5);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) key = e.code;
  else if (e.code === "Space") key = "Space";
  else if (e.code === "Pause") key = "Pause";
  if (!key) return null;
  const mods = [
    e.ctrlKey && "Ctrl",
    e.altKey && "Alt",
    e.shiftKey && "Shift",
    e.metaKey && "Super",
  ];
  const m = mods.filter(Boolean) as string[];
  if (m.length === 0) return null;
  return [...m, key].join("+");
}
