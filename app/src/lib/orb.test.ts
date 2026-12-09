import { describe, expect, it } from "vitest";
import { levelAmount, orbTarget, OrbRenderer } from "./orb";
import type { GateState } from "./types";

const ALL: GateState[] = ["open", "hold", "ducked", "muted", "manual_mute", "bypassed"];

describe("orb", () => {
  it("maps output level to 0..1", () => {
    expect(levelAmount(-120)).toBe(0);
    expect(levelAmount(0)).toBe(1);
    expect(levelAmount(NaN)).toBe(0);
  });
  it("grows with the voice only while live", () => {
    expect(orbTarget("open", 1, 0, true).radius).toBeGreaterThan(
      orbTarget("open", 0, 0, true).radius,
    );
    expect(orbTarget("muted", 1, 0, true).radius).toBe(orbTarget("muted", 0, 0, true).radius);
  });
  it("breathes only when motion is allowed", () => {
    const a = orbTarget("ducked", 0, 0, false).radius;
    const b = orbTarget("ducked", 0, 2, false).radius;
    expect(a).not.toBe(b);
    expect(orbTarget("ducked", 0, 0, true).radius).toBe(orbTarget("ducked", 0, 2, true).radius);
  });
  it("marks manual mute and bypass with a ring, not just colour", () => {
    expect(orbTarget("manual_mute", 0, 0, true).ring).toBe("mute");
    expect(orbTarget("bypassed", 0, 0, true).ring).toBe("outline");
  });
  it("stays within the canvas for every state and level", () => {
    for (const s of ALL)
      for (const l of [0, 0.5, 1])
        for (const t of [0, 1.3, 3.7]) {
          const o = orbTarget(s, l, t, false);
          expect(o.radius).toBeGreaterThan(0.4);
          expect(o.radius).toBeLessThanOrEqual(0.8);
          expect(o.glow).toBeGreaterThanOrEqual(0);
          expect(o.glow).toBeLessThanOrEqual(1);
        }
  });
  it("attacks fast and releases slowly", () => {
    const r = new OrbRenderer();
    r.step(orbTarget("open", 0, 0, true), "open", 0.016, true);
    const up = r.step(orbTarget("open", 1, 0, true), "open", 0.016, true).radius;
    const r2 = new OrbRenderer();
    r2.step(orbTarget("open", 1, 0, true), "open", 0.016, true);
    const down = r2.step(orbTarget("open", 0, 0, true), "open", 0.016, true).radius;
    const lo = orbTarget("open", 0, 0, true).radius;
    const hi = orbTarget("open", 1, 0, true).radius;
    expect((up - lo) / (hi - lo)).toBeGreaterThan(0.5);
    expect((hi - down) / (hi - lo)).toBeLessThan(0.2);
  });
});
