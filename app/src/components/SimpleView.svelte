<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { amountWord, gateHint, gateLabel } from "../lib/format";
  import Icon, { type IconName } from "./Icon.svelte";
  import Meter from "./Meter.svelte";
  import MuteButton from "./MuteButton.svelte";
  import Orb from "./Orb.svelte";
  import PresetChips from "./PresetChips.svelte";
  import Slider from "./Slider.svelte";
  import Toggle from "./Toggle.svelte";

  const m = $derived(app.meters);
  const idle = $derived(app.status?.idle ?? false);
  // The announced state changes only when the label changes (not 30×/s).
  const label = $derived(gateLabel(m.gate, idle));
  const hint = $derived(gateHint(m.gate, idle, app.settings.hotkey_mute));
  const expert = $derived(app.settings.advanced);

  const warmthWord = (v: number) =>
    v < 0.2 ? "Natural" : v < 0.45 ? "Light" : v < 0.8 ? "Warm" : "Rich";

  // The four places people use Resona; each is a built-in preset.
  const PLACES: { id: string; name: string; hint: string; icon: IconName }[] = [
    { id: "quiet-room", name: "Quiet room", hint: "Home or a quiet office", icon: "home" },
    { id: "cafe", name: "Busy place", hint: "Café, open office, people talking", icon: "cup" },
    { id: "speaker", name: "Laptop speakers", hint: "No headphones on", icon: "laptop" },
    { id: "bluetooth", name: "Headset", hint: "Bluetooth headset or earbuds", icon: "headset" },
  ];
  const placeIds = PLACES.map((p) => p.id);
  const place = $derived(app.settings.active_preset);
  const placeKnown = $derived(placeIds.includes(place));

  const monitor = $derived(app.status?.monitor ?? false);
  const DELAYS = [
    { ms: 0, name: "As I talk" },
    { ms: 1000, name: "1 s later" },
    { ms: 3000, name: "3 s later" },
  ];
  const delay = $derived(app.settings.monitor_delay_ms);
  const delayKnown = $derived(DELAYS.some((d) => d.ms === delay));
  function setDelay(ms: number) {
    void app.saveSettings({ monitor_delay_ms: ms });
  }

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
</script>

<section class="hero" aria-label="Microphone status">
  <div class="orb">
    <Orb size={140} />
  </div>
  <div class="state" role="status" aria-live="polite">
    <p class="label" data-state={m.gate}>{label}</p>
    <p class="hint">{hint}</p>
  </div>
  <MuteButton />
</section>

<section class="meters" aria-label="Levels">
  <Meter label="Your mic" rmsDb={m.in_rms_db} peakDb={m.in_peak_db} numbers={expert} />
  <Meter label="What others hear" rmsDb={m.out_rms_db} peakDb={m.out_peak_db} numbers={expert} />
</section>

<section class="card" aria-labelledby="place-title">
  <div class="card-head">
    <h2 id="place-title">Where are you?</h2>
    <p>Resona tunes its noise removal for the place you're in.</p>
  </div>
  {#if expert}
    <PresetChips />
  {:else}
    <div
      class="places"
      role="radiogroup"
      aria-labelledby="place-title"
      tabindex="-1"
      onkeydown={(e) => roving(e, placeIds, place, (id) => app.applyPreset(id))}
    >
      {#each PLACES as p, i (p.id)}
        <button
          role="radio"
          class="place"
          aria-checked={place === p.id}
          aria-describedby="place-{p.id}-hint"
          tabindex={place === p.id || (!placeKnown && i === 0) ? 0 : -1}
          onclick={() => app.applyPreset(p.id)}
        >
          <Icon name={p.icon} size={22} />
          <strong>{p.name}</strong>
          <span id="place-{p.id}-hint">{p.hint}</span>
        </button>
      {/each}
    </div>
  {/if}
  <div class="recal">
    <p id="recal-hint">
      Moved somewhere new, or the noise changed? Resona re-learns the room in about 10 seconds.
    </p>
    <button class="btn" aria-describedby="recal-hint" onclick={() => (app.dialog = "calibrate")}>
      <Icon name="target" size={18} /> Recalibrate
    </button>
  </div>
</section>

<section class="card" aria-labelledby="voice-title">
  <div class="card-head">
    <h2 id="voice-title">Your voice</h2>
  </div>
  <Slider
    id="s-noise"
    icon="waves"
    label="Background noise removal"
    value={app.simple.noise_removal}
    display={amountWord(app.simple.noise_removal)}
    hint="Fans, typing and chatter. Turn it down if your voice sounds thin or watery."
    onchange={(v) => app.setSimple({ ...app.simple, noise_removal: v })}
  />
  <Slider
    id="s-warmth"
    icon="flame"
    label="Voice warmth"
    value={app.simple.richness}
    display={warmthWord(app.simple.richness)}
    hint="Adds depth and body, like a good studio mic. Lower sounds more like your bare mic."
    onchange={(v) => app.setSimple({ ...app.simple, richness: v })}
  />
</section>

<section class="card" aria-labelledby="hear-title">
  <div class="card-head with-icon">
    <Icon name="headphones" size={22} />
    <div>
      <h2 id="hear-title">Hear yourself</h2>
      <p>Put on headphones and listen to what others hear on your calls.</p>
    </div>
  </div>
  <Toggle
    id="monitor"
    label="Listen to my voice"
    checked={monitor}
    onchange={(v) => app.bridge?.setMonitor(v)}
  />
  {#if monitor}
    <div
      class="segs"
      role="radiogroup"
      aria-label="When to hear it"
      tabindex="-1"
      onkeydown={(e) =>
        roving(
          e,
          DELAYS.map((d) => d.ms),
          delay,
          setDelay,
        )}
    >
      {#each DELAYS as d, i (d.ms)}
        <button
          role="radio"
          class="seg"
          aria-checked={delay === d.ms}
          tabindex={delay === d.ms || (!delayKnown && i === 0) ? 0 : -1}
          onclick={() => setDelay(d.ms)}>{d.name}</button
        >
      {/each}
    </div>
    <p class="small">
      Hearing yourself a moment later is easier: say a sentence, then listen to it.
    </p>
  {/if}
  <Toggle
    id="compare"
    label="Turn Resona off to compare"
    hint="Your call hears the raw mic too while this is on. Shortcut: {app.settings.hotkey_bypass}."
    checked={app.bypass}
    onchange={() => app.toggleBypass()}
  />
  <button class="link more" onclick={() => (app.dialog = "hear")}>
    Record a test, or hear it as a phone caller would <Icon name="chevron" size={16} />
  </button>
</section>

<style>
  .hero {
    display: grid;
    justify-items: center;
    gap: 4px;
    padding: 0 20px 12px;
  }
  .orb {
    width: 140px;
    height: 140px;
  }
  .state {
    text-align: center;
  }
  .label {
    margin: 0;
    font-size: 24px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .label[data-state="manual_mute"] {
    color: var(--manual);
  }
  .hint {
    margin: 0 0 8px;
    color: var(--text-2);
  }
  .meters {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
    padding: 0 24px 16px;
  }
  .card {
    display: grid;
    gap: 12px;
    margin: 0 16px 12px;
    padding: 16px;
    border-radius: var(--radius-card, 14px);
    background: var(--surface-1);
    border: 1px solid var(--hairline);
  }
  .card-head h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .card-head p,
  .small {
    margin: 2px 0 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .with-icon {
    display: flex;
    gap: 10px;
    align-items: flex-start;
  }
  .with-icon > :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--live);
  }
  .places {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  .place {
    display: grid;
    gap: 2px;
    justify-items: start;
    text-align: left;
    padding: 10px 12px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font: inherit;
    transition:
      background var(--t-fast) var(--ease),
      border-color var(--t-fast) var(--ease);
  }
  .place :global(svg) {
    margin-bottom: 4px;
    color: var(--text-2);
  }
  .place span {
    font-size: 12px;
    color: var(--text-2);
  }
  .place:hover {
    background: var(--surface-2);
  }
  .place[aria-checked="true"] {
    border-color: var(--live);
    background: rgba(61, 219, 184, 0.1);
  }
  .place[aria-checked="true"] :global(svg) {
    color: var(--live);
  }
  .recal {
    display: flex;
    align-items: center;
    gap: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--hairline);
  }
  .recal p {
    flex: 1;
    margin: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .recal .btn {
    flex: none;
  }
  .segs {
    display: flex;
    gap: 6px;
  }
  .seg {
    flex: 1;
    height: 32px;
    padding: 0 8px;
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
  .more {
    border: 0;
    background: none;
    padding: 0;
    color: var(--live);
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    justify-self: start;
  }
</style>
