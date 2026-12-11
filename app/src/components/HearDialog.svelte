<script lang="ts">
  import { app } from "../lib/app.svelte";
  import type { ListenAs } from "../lib/types";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import Slider from "./Slider.svelte";
  import Toggle from "./Toggle.svelte";

  const rec = $derived(app.status?.recording ?? "idle");
  const monitor = $derived(app.status?.monitor ?? false);
  let which = $state<"before" | "after">("after");

  const LISTEN: { id: ListenAs; label: string; hint: string }[] = [
    { id: "direct", label: "Resona output", hint: "Exactly what Resona sends to your call app" },
    { id: "call", label: "On a call", hint: "Teams, Zoom or Meet on a good connection" },
    { id: "weak_call", label: "Weak connection", hint: "Low bandwidth, some audio lost" },
    { id: "phone", label: "Phone dial-in", hint: "Someone listening on a phone line" },
  ];
  const DELAYS = [0, 500, 1000, 2000, 5000];

  const listen = $derived(app.settings.listen_as);
  // The slider moves the local value at once; the setting is saved when it settles.
  let delay = $state(app.settings.monitor_delay_ms);
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  function setDelay(ms: number) {
    delay = ms;
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => app.saveSettings({ monitor_delay_ms: ms }), 200);
  }
  const fmtDelay = (ms: number) =>
    ms === 0 ? "Live" : ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(ms % 1000 ? 1 : 0)} s`;
  const latency = $derived(app.status?.monitor_latency_ms ?? 0);
  const fmtLatency = (ms: number) =>
    ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`;

  /** Arrow keys move within a radio group (one tab stop per group). */
  function roving<T>(e: KeyboardEvent, items: readonly T[], current: T, pick: (v: T) => void) {
    const keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"];
    if (!keys.includes(e.key)) return;
    e.preventDefault();
    const n = items.length;
    const i = Math.max(0, items.indexOf(current));
    const next =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? n - 1
          : (i + (e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : n - 1)) % n;
    pick(items[next] as T);
    const group = e.currentTarget as HTMLElement;
    queueMicrotask(() => group.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus());
  }

  // The recording lives in memory only while this panel is open (docs/PRIVACY.md).
  $effect(() => () => {
    if (saveTimer) clearTimeout(saveTimer);
    void app.bridge?.discardRecording();
  });
</script>

<Dialog title="Hear yourself" onclose={() => (app.dialog = null)}>
  <p>
    Hear what you sound like — live as you talk, or recorded and played back — through your default
    speakers or headphones. Nothing is saved.
  </p>

  <section aria-labelledby="listen-title">
    <h3 id="listen-title">Listen as</h3>
    <div
      class="cards"
      role="radiogroup"
      aria-labelledby="listen-title"
      tabindex="-1"
      onkeydown={(e) =>
        roving(
          e,
          LISTEN.map((l) => l.id),
          listen,
          (v) => app.saveSettings({ listen_as: v }),
        )}
    >
      {#each LISTEN as l (l.id)}
        <button
          role="radio"
          class="card"
          aria-checked={listen === l.id}
          tabindex={listen === l.id ? 0 : -1}
          onclick={() => app.saveSettings({ listen_as: l.id })}
        >
          <strong>{l.label}</strong>
          <span>{l.hint}</span>
        </button>
      {/each}
    </div>
    <p class="small">
      Calls are simulated with the Opus codec at the bitrates calls really use, so you hear the far
      end, not an ideal copy. Your call app's own noise suppression isn't included.
    </p>
  </section>

  <section aria-labelledby="live-title">
    <h3 id="live-title">Live</h3>
    <Toggle
      id="dlg-monitor"
      label="Live monitor"
      hint="Hear yourself as you talk. Use headphones so the speakers don't feed back into the mic."
      checked={monitor}
      onchange={(v) => app.bridge?.setMonitor(v)}
    />
    <div
      class="row chips"
      role="radiogroup"
      aria-label="Monitor delay"
      tabindex="-1"
      onkeydown={(e) => roving(e, DELAYS, DELAYS.includes(delay) ? delay : -1, setDelay)}
    >
      {#each DELAYS as d (d)}
        <button
          role="radio"
          class="seg"
          aria-checked={delay === d}
          tabindex={delay === d || (d === 0 && !DELAYS.includes(delay)) ? 0 : -1}
          onclick={() => setDelay(d)}>{fmtDelay(d)}</button
        >
      {/each}
    </div>
    <Slider
      id="monitor-delay"
      label="Delay"
      value={delay}
      min={0}
      max={5000}
      step={50}
      display={fmtDelay(delay)}
      hint="Live to hear yourself as you speak; a second or two to talk first and then listen back."
      onchange={setDelay}
    />
    {#if monitor}
      <p class="small num" role="status">
        You hear yourself about {fmtLatency(latency)} after you speak{delay === 0
          ? " — noise removal itself needs about 30 ms"
          : ""}.
      </p>
    {/if}
  </section>

  <section aria-labelledby="rec-title">
    <h3 id="rec-title">Record and compare</h3>
    <p class="small">
      Record 10 seconds, then play it back as <strong
        >{LISTEN.find((l) => l.id === listen)?.label.toLowerCase()}</strong
      >, with or without Resona.
    </p>
    <div class="row">
      <button class="btn" disabled={rec === "recording"} onclick={() => app.bridge?.recordStart()}>
        <Icon name="record" />
        {rec === "recording" ? "Recording… talk now" : "Record 10 s"}
      </button>
    </div>
    {#if rec === "ready" || rec === "playing"}
      <div class="row">
        <div
          class="row"
          role="radiogroup"
          aria-label="Version to play"
          tabindex="-1"
          onkeydown={(e) => roving(e, ["before", "after"] as const, which, (v) => (which = v))}
        >
          <button
            role="radio"
            class="seg"
            aria-checked={which === "before"}
            tabindex={which === "before" ? 0 : -1}
            onclick={() => (which = "before")}>Without Resona</button
          >
          <button
            role="radio"
            class="seg"
            aria-checked={which === "after"}
            tabindex={which === "after" ? 0 : -1}
            onclick={() => (which = "after")}>With Resona</button
          >
        </div>
        {#if rec === "playing"}
          <button class="btn" onclick={() => app.bridge?.stopPlayback()}
            ><Icon name="stop" /> Stop</button
          >
        {:else}
          <button class="btn primary" onclick={() => app.bridge?.playback(which)}
            ><Icon name="play" /> Play</button
          >
        {/if}
      </div>
    {/if}
  </section>
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
  }
  .small {
    font-size: 12px;
    color: var(--text-3);
  }
  section {
    display: grid;
    gap: 10px;
    padding-top: 12px;
    border-top: 1px solid var(--hairline);
  }
  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
  }
  .cards {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .card {
    display: grid;
    gap: 2px;
    text-align: left;
    padding: 10px 12px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font: inherit;
  }
  .card span {
    font-size: 12px;
    color: var(--text-2);
  }
  .card[aria-checked="true"] {
    border-color: var(--focus);
    background: rgba(91, 140, 255, 0.12);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .seg {
    height: 32px;
    padding: 0 12px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    font: inherit;
  }
  .seg[aria-checked="true"] {
    background: var(--text);
    color: var(--bg);
  }
</style>
