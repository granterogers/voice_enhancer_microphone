import { describe, expect, it } from "vitest";
import defaults from "./defaults.json";
import {
  amountWord,
  applySimple,
  fmtDb,
  fmtHz,
  gateLabel,
  hotkeyFromEvent,
  isValidHotkey,
  joinApps,
  jsonEqual,
  meterPos,
  simpleFromParams,
} from "./format";
import type { EngineParams, GateState } from "./types";

const P = defaults.params as EngineParams;

describe("formatting", () => {
  it("formats dB with a real minus sign and infinity", () => {
    expect(fmtDb(-18)).toBe("−18.0 dB");
    expect(fmtDb(3.25, 1)).toBe("+3.3 dB");
    expect(fmtDb(0)).toBe("0.0 dB");
    expect(fmtDb(-0.01, 1)).toBe("0.0 dB");
    expect(fmtDb(-200)).toBe("−∞ dB");
    expect(fmtDb(null)).toBe("—");
    expect(fmtDb(-18, 0, "dBFS")).toBe("−18 dBFS");
  });
  it("formats frequencies", () => {
    expect(fmtHz(80)).toBe("80 Hz");
    expect(fmtHz(4000)).toBe("4 kHz");
    expect(fmtHz(11500)).toBe("11.5 kHz");
  });
  it("maps meter positions on a −60..0 dB scale", () => {
    expect(meterPos(-60)).toBe(0);
    expect(meterPos(0)).toBe(1);
    expect(meterPos(-30)).toBeCloseTo(0.5);
    expect(meterPos(-120)).toBe(0);
    expect(meterPos(6)).toBe(1);
    expect(meterPos(NaN)).toBe(0);
  });
  it("names every gate state in words", () => {
    const states: GateState[] = ["open", "hold", "ducked", "muted", "manual_mute", "bypassed"];
    for (const s of states) expect(gateLabel(s).length).toBeGreaterThan(2);
    expect(gateLabel("open")).toBe("Live");
    expect(gateLabel("manual_mute", true)).toBe("Muted");
    expect(gateLabel("open", true)).toBe("Standing by");
  });
  it("joins app names", () => {
    expect(joinApps([])).toBe("");
    expect(joinApps(["Teams", "Teams"])).toBe("Teams");
    expect(joinApps(["Teams", "Zoom"])).toBe("Teams and Zoom");
    expect(joinApps(["Teams", "Zoom", "Chrome", "Slack"])).toBe("Teams, Zoom and 2 more");
  });
  it("words amounts", () => {
    expect(amountWord(0)).toBe("Gentle");
    expect(amountWord(1)).toBe("Maximum");
  });
});

describe("simple controls", () => {
  it("round-trips through the engine mapping", () => {
    const s = { noise_removal: 0.3, sensitivity: 0.8, richness: 0.25, loudness: 0.6 };
    const back = simpleFromParams(applySimple(P, s));
    for (const k of Object.keys(s) as (keyof typeof s)[]) expect(back[k]).toBeCloseTo(s[k], 5);
  });
  it("matches params.rs for the defaults", () => {
    const s = simpleFromParams(P);
    // 24 dB while talking, on the cubic scale: mid-slider.
    expect(s.noise_removal).toBeCloseTo(Math.cbrt(14 / 90));
    expect(s.sensitivity).toBeCloseTo(0.5);
    expect(s.loudness).toBeCloseTo((-18 + 24) / 12);
  });
  it("clamps and does not mutate the input", () => {
    const before = JSON.stringify(P);
    const p = applySimple(P, { noise_removal: 5, sensitivity: -1, richness: NaN, loudness: 0.5 });
    expect(JSON.stringify(P)).toBe(before);
    expect(p.atten_limit_db).toBe(100);
    expect(p.gate.vad_open).toBeCloseTo(0.8);
    expect(p.eq.presence_db).toBe(2);
    expect(p.gate.vad_stay).toBeLessThanOrEqual(p.gate.vad_open);
  });
});

describe("hotkeys", () => {
  it("validates accelerators like the host does", () => {
    for (const ok of ["Ctrl+Alt+M", "Ctrl+Shift+F12", "Alt+Space", "Super+Shift+1"])
      expect(isValidHotkey(ok)).toBe(true);
    for (const bad of ["M", "Ctrl+Ctrl+M", "Ctrl+Alt+m", "Ctrl+F25", "Hyper+M", ""])
      expect(isValidHotkey(bad)).toBe(false);
  });
  it("builds accelerators from key events", () => {
    const e = {
      key: "m",
      code: "KeyM",
      ctrlKey: true,
      altKey: true,
      shiftKey: false,
      metaKey: false,
    };
    expect(hotkeyFromEvent(e)).toBe("Ctrl+Alt+M");
    expect(hotkeyFromEvent({ ...e, ctrlKey: false, altKey: false })).toBeNull();
    expect(hotkeyFromEvent({ ...e, code: "ControlLeft" })).toBeNull();
    expect(isValidHotkey(hotkeyFromEvent({ ...e, code: "F9" })!)).toBe(true);
  });
});

describe("jsonEqual", () => {
  it("compares nested params with float tolerance", () => {
    const a = structuredClone(P);
    const b = structuredClone(P);
    b.gate.hold_ms += 1e-6;
    expect(jsonEqual(a, b)).toBe(true);
    b.gate.hold_ms = 10;
    expect(jsonEqual(a, b)).toBe(false);
  });
});
