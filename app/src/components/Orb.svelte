<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { levelAmount, orbTarget, OrbRenderer } from "../lib/orb";

  let { size = 220 }: { size?: number } = $props();
  let canvas: HTMLCanvasElement;

  $effect(() => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = Math.max(1, window.devicePixelRatio || 1);
    const px = Math.round(size * dpr);
    canvas.width = px;
    canvas.height = px;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const r = new OrbRenderer();
    let raf = 0;
    let last = performance.now();
    const frame = (now: number) => {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      const m = app.latestMeters;
      const idle = app.status?.idle && m.gate !== "manual_mute";
      const state = idle ? "muted" : m.gate;
      const still = mq.matches;
      const target = orbTarget(state, levelAmount(m.out_rms_db), now / 1000, still);
      OrbRenderer.draw(ctx, px, r.step(target, state, dt, still));
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  });
</script>

<canvas bind:this={canvas} style:width="{size}px" style:height="{size}px" aria-hidden="true"
></canvas>

<style>
  canvas {
    display: block;
  }
</style>
