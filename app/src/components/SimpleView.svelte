<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { amountWord, gateHint, gateLabel } from "../lib/format";
  import DevicesCard from "./DevicesCard.svelte";
  import Icon from "./Icon.svelte";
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

  const monitor = $derived(app.status?.monitor ?? false);
  const raw = $derived(app.status?.monitor_raw ?? false);
  const playingOn = $derived(app.status?.monitor_device ?? "");
  function setRaw(v: boolean) {
    void app.bridge?.setMonitorRaw(v);
  }

  // "Only my voice"
  const vid = $derived(app.status?.voice_id);
  const voiceOn = $derived(app.params.voice_id);
  const voiceHint = $derived.by(() => {
    if (!vid) return "";
    if (!vid.available) return "Not available: the voice model didn't load.";
    if (!vid.learned)
      return vid.learned_elsewhere
        ? "Resona knows your voice on another mic. Recalibrate or do a voice check to learn it on this one."
        : "Recalibrate or do a voice check so Resona learns how you sound.";
    if (!voiceOn) return "Off: every voice the mic hears reaches your call.";
    return vid.verdict === "other"
      ? "Keeping another voice out of your call right now."
      : "Voices that aren't yours (a video, the TV, someone nearby) stay out of your call.";
  });
  const DELAYS = [
    { ms: 0, name: "Live" },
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

<section class="card" aria-labelledby="voice-title">
  <div class="card-head">
    <h2 id="voice-title">Your voice</h2>
  </div>
  {#if expert}
    <PresetChips />
  {/if}
  <Slider
    id="s-noise"
    icon="waves"
    label="Background noise removal"
    value={app.simple.noise_removal}
    display={amountWord(app.simple.noise_removal)}
    hint="How much room noise Resona removes while you talk; between words is always silent. Lower keeps more of your natural voice."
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
  <div class="onlyme" class:keeping={voiceOn && vid?.learned && vid.verdict === "other"}>
    <Toggle
      id="only-me"
      label="Only my voice"
      hint={voiceHint}
      checked={voiceOn && (vid?.learned ?? false)}
      onchange={(v) => {
        if (vid?.learned) app.edit((p) => (p.voice_id = v));
        else app.dialog = "calibrate";
      }}
    />
  </div>
  <div class="recal">
    <p id="vc-hint">
      How do you really sound? Read a few sentences and see what your mic and Resona do to your
      voice.
    </p>
    <button
      class="btn primary"
      aria-describedby="vc-hint"
      onclick={() => (app.dialog = "voice-check")}
    >
      <Icon name="ear" size={18} /> Voice check
    </button>
  </div>
  <div class="recal">
    <p id="recal-hint">
      Moved somewhere new, or the noise changed? Resona re-learns the room in about 10 seconds.
    </p>
    <button class="btn" aria-describedby="recal-hint" onclick={() => (app.dialog = "calibrate")}>
      <Icon name="target" size={18} /> Recalibrate
    </button>
  </div>
</section>

<section class="card" aria-labelledby="hear-title" id="hear">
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
    <button
      type="button"
      class="ab"
      class:off={raw}
      role="switch"
      aria-checked={!raw}
      aria-describedby="src-hint"
      onclick={() => setRaw(!raw)}
    >
      <span class="ab-label">Resona effects</span>
      <span class="ab-state">{raw ? "Off" : "On"}</span>
      <span class="ab-knob" aria-hidden="true"></span>
    </button>
    <p class="small" id="src-hint">
      {#if raw}
        You're hearing your bare microphone, nothing added or taken away. Only you hear this: your
        call still gets Resona.
      {:else}
        You're hearing what others hear on your calls. Tap to switch the effects off and compare.
      {/if}
    </p>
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
    <p class="small playing" role="status">
      {#if playingOn}
        <Icon name="speaker" size={14} /> Playing on <strong>{playingOn}</strong>. It follows your
        Windows speakers, so switch below.
      {:else}
        <Icon name="alert" size={14} /> No speakers or headphones to play on. Plug some in or pick them
        below.
      {/if}
    </p>
  {/if}
  <Toggle
    id="compare"
    label="Bypass Resona on my call"
    hint="Your call gets the raw mic while this is on. Shortcut: {app.settings.hotkey_bypass}."
    checked={app.bypass}
    onchange={() => app.toggleBypass()}
  />
  <button class="link more" onclick={() => (app.dialog = "hear")}>
    Record a test, or hear it as a phone caller would <Icon name="chevron" size={16} />
  </button>
</section>

<DevicesCard />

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
  .playing {
    overflow-wrap: anywhere;
  }
  .onlyme {
    padding-top: 12px;
    border-top: 1px solid var(--hairline);
  }
  .onlyme.keeping :global(p) {
    color: var(--live);
  }
  .ab {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 52px;
    padding: 0 76px 0 16px;
    border-radius: 14px;
    border: 1px solid var(--live);
    background: color-mix(in srgb, var(--live) 14%, transparent);
    color: var(--text);
    font: inherit;
    cursor: pointer;
    text-align: left;
  }
  .ab-label {
    flex: 1;
    font-weight: 600;
  }
  .ab-state {
    font-weight: 600;
    color: var(--live);
  }
  .ab-knob {
    position: absolute;
    right: 12px;
    top: 50%;
    width: 48px;
    height: 28px;
    margin-top: -14px;
    border-radius: 999px;
    background: var(--live);
  }
  .ab-knob::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 23px;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--surface-1);
    transition: left 120ms ease;
  }
  .ab.off {
    border-color: var(--hairline-2);
    background: transparent;
  }
  .ab.off .ab-state {
    color: var(--text-2);
  }
  .ab.off .ab-knob {
    background: var(--hairline-2);
  }
  .ab.off .ab-knob::after {
    left: 3px;
  }
  @media (prefers-reduced-motion: reduce) {
    .ab-knob::after {
      transition: none;
    }
  }
  .playing :global(svg) {
    vertical-align: -2px;
    margin-right: 2px;
  }
  .playing strong {
    color: var(--text);
    font-weight: 500;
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
