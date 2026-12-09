import { describe, expect, it } from "vitest";
import { MockGate, speechEnvelope } from "./mock-bridge";

describe("mock host", () => {
  it("speech envelope has phrases and pauses", () => {
    let on = 0;
    for (let t = 0; t < 20; t += 0.01) if (speechEnvelope(t) > 0.05) on++;
    expect(on).toBeGreaterThan(400);
    expect(on).toBeLessThan(1700);
  });
  it("gate follows the engine's default timings", () => {
    const g = new MockGate();
    expect(g.step(0, true)).toBe("open");
    expect(g.step(0.2, false)).toBe("hold");
    expect(g.step(0.5, false)).toBe("ducked");
    expect(g.step(2.0, false)).toBe("ducked");
    expect(g.step(3.0, false)).toBe("muted");
    expect(g.step(3.1, true)).toBe("open");
  });
});
