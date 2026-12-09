// The orb: one glance tells you whether your voice is going out (docs/VISUAL_STYLE.md).
// `orbTarget` is pure (unit-tested); `OrbRenderer` smooths toward it and draws on a canvas.

import type { GateState } from "./types";

export interface OrbLook {
  /** Core colours (inner → outer). */
  inner: string;
  outer: string;
  /** 0..1 radius scale of the core within the canvas. */
  radius: number;
  /** 0..1 glow strength. */
  glow: number;
  /** 0..1 core opacity. */
  alpha: number;
  /** Outline-only (bypass) or ring (manual mute). */
  ring: "none" | "outline" | "mute";
}

const C = {
  live: "#3DDBB8",
  live2: "#5B8CFF",
  hold: "#2FA58C",
  duck: "#6A6FD8",
  muted: "#3A4152",
  manual: "#FF5A6A",
  core: "#151922",
};

/** Level-following amount (0..1) from the output RMS in dBFS. */
export function levelAmount(outRmsDb: number): number {
  if (!Number.isFinite(outRmsDb)) return 0;
  return Math.min(1, Math.max(0, (outRmsDb + 50) / 38));
}

/**
 * Target look for a gate state at time `t` (s). `level` is levelAmount(); `still` disables
 * breathing (prefers-reduced-motion).
 */
export function orbTarget(state: GateState, level: number, t: number, still: boolean): OrbLook {
  const breathe = (period: number, depth: number) =>
    still ? 0 : depth * (0.5 - 0.5 * Math.cos((2 * Math.PI * t) / period));
  switch (state) {
    case "open":
      return {
        inner: C.live,
        outer: C.live2,
        radius: 0.6 + 0.14 * level,
        glow: 0.45 + 0.55 * level,
        alpha: 1,
        ring: "none",
      };
    case "hold":
      return {
        inner: C.hold,
        outer: C.live2,
        radius: 0.6 + 0.1 * level,
        glow: 0.25 + 0.3 * level,
        alpha: 1,
        ring: "none",
      };
    case "ducked":
      return {
        inner: C.duck,
        outer: C.duck,
        radius: 0.56 + breathe(4, 0.035),
        glow: 0.12 + breathe(4, 0.1),
        alpha: 0.6,
        ring: "none",
      };
    case "muted":
      return {
        inner: C.muted,
        outer: C.muted,
        radius: 0.54 + breathe(6, 0.025),
        glow: 0,
        alpha: 0.9,
        ring: "none",
      };
    case "manual_mute":
      return { inner: C.core, outer: C.core, radius: 0.56, glow: 0, alpha: 1, ring: "mute" };
    case "bypassed":
      return { inner: C.live, outer: C.live2, radius: 0.58, glow: 0, alpha: 0, ring: "outline" };
  }
}

function hexToRgb(h: string): [number, number, number] {
  const n = parseInt(h.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function mix(a: string, b: string, k: number): string {
  const x = hexToRgb(a);
  const y = hexToRgb(b);
  const c = x.map((v, i) => Math.round(v + (y[i]! - v) * k));
  return `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

/** Smooths the orb toward its target: fast attack, ~120 ms release; colours cross-fade. */
export class OrbRenderer {
  private cur: OrbLook | null = null;
  private colorK = 1;
  private from: OrbLook | null = null;
  private lastState: GateState | null = null;

  step(target: OrbLook, state: GateState, dt: number, still: boolean): OrbLook {
    if (!this.cur) {
      this.cur = { ...target };
      this.lastState = state;
      return this.cur;
    }
    if (state !== this.lastState) {
      this.from = { ...this.cur };
      this.colorK = 0;
      this.lastState = state;
    }
    this.colorK = still ? 1 : Math.min(1, this.colorK + dt / 0.2);
    const up = 1 - Math.exp(-dt / 0.015);
    const down = 1 - Math.exp(-dt / 0.12);
    const follow = (a: number, b: number) => a + (b - a) * (b > a ? up : down);
    const from = this.from ?? target;
    this.cur = {
      inner: mix(from.inner, target.inner, this.colorK),
      outer: mix(from.outer, target.outer, this.colorK),
      radius: follow(this.cur.radius, target.radius),
      glow: follow(this.cur.glow, target.glow),
      alpha: this.cur.alpha + (target.alpha - this.cur.alpha) * Math.min(1, dt / 0.2),
      ring: target.ring,
    };
    return this.cur;
  }

  static draw(ctx: CanvasRenderingContext2D, size: number, look: OrbLook) {
    const c = size / 2;
    ctx.clearRect(0, 0, size, size);
    const r = (size / 2) * look.radius * 0.82;
    if (look.glow > 0.01) {
      const g = ctx.createRadialGradient(c, c, r * 0.8, c, c, size / 2);
      const [gr, gg, gb] = hexToRgb(look.outer);
      g.addColorStop(0, `rgba(${gr},${gg},${gb},${0.35 * look.glow})`);
      g.addColorStop(1, `rgba(${gr},${gg},${gb},0)`);
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, size, size);
    }
    if (look.alpha > 0.01) {
      if (look.ring === "mute") {
        ctx.fillStyle = look.inner;
      } else {
        const g = ctx.createRadialGradient(c - r * 0.35, c - r * 0.4, r * 0.1, c, c, r);
        g.addColorStop(0, mix(look.inner, "#ffffff", 0.18));
        g.addColorStop(0.55, look.inner);
        g.addColorStop(1, look.outer);
        ctx.fillStyle = g;
      }
      ctx.globalAlpha = look.alpha;
      ctx.beginPath();
      ctx.arc(c, c, r, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 1;
    }
    if (look.ring === "outline") {
      ctx.strokeStyle = C.live;
      ctx.lineWidth = size * 0.012;
      ctx.setLineDash([size * 0.03, size * 0.02]);
      ctx.beginPath();
      ctx.arc(c, c, r, 0, Math.PI * 2);
      ctx.stroke();
      ctx.setLineDash([]);
    } else if (look.ring === "mute") {
      ctx.strokeStyle = C.manual;
      ctx.lineWidth = size * 0.022;
      ctx.beginPath();
      ctx.arc(c, c, r, 0, Math.PI * 2);
      ctx.stroke();
      // Slash glyph.
      const d = r * 0.5;
      ctx.lineCap = "round";
      ctx.lineWidth = size * 0.028;
      ctx.beginPath();
      ctx.moveTo(c - d, c - d);
      ctx.lineTo(c + d, c + d);
      ctx.stroke();
    }
  }
}
