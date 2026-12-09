/**
 * The hero's "live" waveform: a few layered sine-modulated lines in the brand gradient, drifting
 * slowly behind the headline. A single still frame when the visitor prefers reduced motion, and
 * paused while off-screen or in a background tab.
 */
export function startHeroWave(canvas: HTMLCanvasElement, still: boolean): void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  let w = 0;
  let h = 0;
  let visible = true;
  let raf = 0;

  const resize = () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    w = canvas.clientWidth;
    h = canvas.clientHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  };

  const draw = (t: number) => {
    ctx.clearRect(0, 0, w, h);
    const grad = ctx.createLinearGradient(0, 0, w, 0);
    grad.addColorStop(0, "rgba(61,219,184,0)");
    grad.addColorStop(0.25, "rgba(61,219,184,0.55)");
    grad.addColorStop(0.75, "rgba(91,140,255,0.55)");
    grad.addColorStop(1, "rgba(91,140,255,0)");
    ctx.strokeStyle = grad;
    const mid = h * 0.86;
    for (let layer = 0; layer < 4; layer++) {
      ctx.globalAlpha = 1 - layer * 0.22;
      ctx.lineWidth = layer === 0 ? 2 : 1.25;
      ctx.beginPath();
      for (let x = 0; x <= w; x += 4) {
        const u = x / w;
        // A speech-like envelope: syllable bumps riding a slow phrase contour.
        const phrase = 0.5 + 0.5 * Math.sin(u * 5.2 - t * 0.00035 + layer);
        const syll = Math.max(0, Math.sin(u * 23 - t * 0.0011 + layer * 0.7));
        const env = Math.pow(Math.sin(Math.PI * u), 1.6) * (0.25 + 0.75 * phrase * syll);
        const carrier = Math.sin(u * 140 + t * 0.004 * (1 + layer * 0.15) + layer * 1.3);
        const y = mid + carrier * env * h * (0.11 - layer * 0.02);
        if (x === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
  };

  const loop = (t: number) => {
    draw(t);
    if (visible && !document.hidden) raf = requestAnimationFrame(loop);
  };
  const kick = () => {
    cancelAnimationFrame(raf);
    if (still) draw(2400);
    else if (visible && !document.hidden) raf = requestAnimationFrame(loop);
  };

  resize();
  new ResizeObserver(() => {
    resize();
    if (still) draw(2400);
  }).observe(canvas);
  new IntersectionObserver((entries) => {
    visible = entries.some((e) => e.isIntersecting);
    kick();
  }).observe(canvas);
  document.addEventListener("visibilitychange", kick);
  kick();
}
