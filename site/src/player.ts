/**
 * Before/after demo player. Both clips play in lockstep (one is muted), so the A/B switch is
 * instant and sample-aligned; the waveform shows both versions, highlighting the one you hear.
 */
interface Waveforms {
  seconds: number;
  scene: string;
  before: number[];
  after: number[];
}

export function fmtTime(s: number): string {
  const t = Math.max(0, Math.floor(s));
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
}

export async function initPlayer(): Promise<void> {
  const root = document.getElementById("player")!;
  const note = document.getElementById("player-note")!;
  const play = document.getElementById("play") as HTMLButtonElement;
  const seek = document.getElementById("seek") as HTMLInputElement;
  const time = document.getElementById("time")!;
  const canvas = document.getElementById("wave") as HTMLCanvasElement;
  const before = document.getElementById("a-before") as HTMLAudioElement;
  const after = document.getElementById("a-after") as HTMLAudioElement;
  const radios = [...root.querySelectorAll<HTMLButtonElement>("[data-ab]")];

  let wf: Waveforms;
  try {
    const res = await fetch("./demo/waveforms.json");
    if (!res.ok) throw new Error(String(res.status));
    wf = (await res.json()) as Waveforms;
  } catch {
    root.dataset.state = "missing";
    note.textContent = "The demo clips are generated when the site is built by CI.";
    return;
  }

  let side: "before" | "after" = "after";
  let progress = 0;
  const sync = () => {
    before.muted = side !== "before";
    after.muted = side !== "after";
    for (const r of radios) r.setAttribute("aria-checked", String(r.dataset.ab === side));
    draw();
  };

  const draw = () => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (canvas.width !== Math.round(w * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const lane = (peaks: number[], top: number, height: number, active: boolean) => {
      const n = peaks.length;
      const bw = w / n;
      for (let i = 0; i < n; i++) {
        const x = i * bw;
        const played = x / w <= progress;
        const amp = Math.max(1, Math.min(1, peaks[i] * 1.6) * height * 0.92);
        ctx.fillStyle = active
          ? played
            ? "#3ddbb8"
            : "rgba(61,219,184,0.45)"
          : played
            ? "rgba(163,169,184,0.55)"
            : "rgba(163,169,184,0.22)";
        ctx.fillRect(x, top + (height - amp) / 2, Math.max(1, bw - 1), amp);
      }
    };
    const gap = 10;
    const laneH = (h - gap) / 2;
    lane(wf.before, 0, laneH, side === "before");
    lane(wf.after, laneH + gap, laneH, side === "after");
    ctx.fillStyle = "rgba(232,234,240,0.9)";
    ctx.fillRect(Math.round(progress * w), 0, 1.5, h);
  };

  const tick = () => {
    const d = before.duration || wf.seconds;
    progress = d ? before.currentTime / d : 0;
    seek.value = String(Math.round(progress * 1000));
    time.textContent = `${fmtTime(before.currentTime)} / ${fmtTime(d)}`;
    // Keep the pair aligned (browsers drift a few ms over a clip).
    if (!before.paused && Math.abs(after.currentTime - before.currentTime) > 0.04) {
      after.currentTime = before.currentTime;
    }
    draw();
    if (!before.paused) requestAnimationFrame(tick);
  };

  const setPlaying = (on: boolean) => {
    root.dataset.state = on ? "playing" : "ready";
    play.setAttribute("aria-label", on ? "Pause" : "Play");
  };

  play.addEventListener("click", async () => {
    if (before.paused) {
      before.preload = after.preload = "auto";
      after.currentTime = before.currentTime;
      try {
        await Promise.all([before.play(), after.play()]);
      } catch {
        note.textContent = "Your browser blocked playback. Press play again.";
        return;
      }
      setPlaying(true);
      requestAnimationFrame(tick);
    } else {
      before.pause();
      after.pause();
      setPlaying(false);
    }
  });
  before.addEventListener("ended", () => {
    after.pause();
    before.currentTime = after.currentTime = 0;
    setPlaying(false);
    tick();
  });
  seek.addEventListener("input", () => {
    const d = before.duration || wf.seconds;
    before.currentTime = after.currentTime = (Number(seek.value) / 1000) * d;
    tick();
  });
  radios.forEach((r, i) => {
    r.addEventListener("click", () => {
      side = r.dataset.ab as "before" | "after";
      sync();
    });
    r.addEventListener("keydown", (e) => {
      if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)) return;
      e.preventDefault();
      const next = radios[(i + 1) % radios.length];
      next.focus();
      next.click();
    });
  });
  // Roving tabindex for the radiogroup.
  const rove = () => radios.forEach((r) => (r.tabIndex = r.dataset.ab === side ? 0 : -1));
  radios.forEach((r) => r.addEventListener("click", rove));
  rove();

  new ResizeObserver(draw).observe(canvas);
  document.getElementById("demo-scene")!.textContent =
    `A voice in a busy café (${wf.scene.replace(/^Café, /, "")}), before and after Resona's ` +
    `default preset — rendered by the current engine on every site build. Switch while it plays.`;
  play.disabled = false;
  seek.disabled = false;
  note.textContent = "Both versions play together, so switching is instant.";
  time.textContent = `0:00 / ${fmtTime(wf.seconds)}`;
  sync();
  setPlaying(false);
}
