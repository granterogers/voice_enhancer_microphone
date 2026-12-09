<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { amountWord, fmtDb, gateHint, gateLabel } from "../lib/format";
  import Meter from "./Meter.svelte";
  import MuteButton from "./MuteButton.svelte";
  import Orb from "./Orb.svelte";
  import PresetChips from "./PresetChips.svelte";
  import Slider from "./Slider.svelte";
  import Icon from "./Icon.svelte";

  const m = $derived(app.meters);
  const idle = $derived(app.status?.idle ?? false);
  // The announced state changes only when the label changes (not 30×/s).
  const label = $derived(gateLabel(m.gate, idle));
  const hint = $derived(gateHint(m.gate, idle, app.settings.hotkey_mute));
  const polishWord = (v: number) =>
    v < 0.15 ? "Natural" : v < 0.45 ? "Subtle" : v < 0.75 ? "Rich" : "Broadcast";
</script>

<section class="hero" aria-label="Microphone status">
  <div class="orb">
    <Orb size={184} />
  </div>
  <div class="state" role="status" aria-live="polite">
    <p class="label" data-state={m.gate}>{label}</p>
    <p class="hint">{hint}</p>
  </div>
  <div class="hero-actions">
    <MuteButton />
    <button
      class="icon-btn ab"
      class:on={app.bypass}
      aria-pressed={app.bypass}
      title="Compare with the raw mic ({app.settings.hotkey_bypass})"
      aria-label="Compare with the raw mic"
      onclick={() => app.toggleBypass()}
    >
      <Icon name="compare" />
    </button>
    <button
      class="icon-btn"
      title="Hear yourself"
      aria-label="Hear yourself"
      onclick={() => (app.dialog = "hear")}
    >
      <Icon name="ear" />
    </button>
  </div>
</section>

<section class="meters" aria-label="Levels">
  <Meter label="Your mic" rmsDb={m.in_rms_db} peakDb={m.in_peak_db} />
  <Meter label="Sent to calls" rmsDb={m.out_rms_db} peakDb={m.out_peak_db} />
</section>

<section class="controls" aria-label="Sound">
  <PresetChips />
  <Slider
    id="s-noise"
    label="Noise removal"
    value={app.simple.noise_removal}
    display={amountWord(app.simple.noise_removal)}
    onchange={(v) => app.setSimple({ ...app.simple, noise_removal: v })}
  />
  <Slider
    id="s-sens"
    label="Mic sensitivity"
    value={app.simple.sensitivity}
    display={amountWord(app.simple.sensitivity)}
    onchange={(v) => app.setSimple({ ...app.simple, sensitivity: v })}
  />
  <Slider
    id="s-polish"
    label="Voice polish"
    value={app.simple.richness}
    display={polishWord(app.simple.richness)}
    onchange={(v) => app.setSimple({ ...app.simple, richness: v })}
  />
  <Slider
    id="s-loud"
    label="Loudness"
    value={app.simple.loudness}
    display={fmtDb(app.params.leveler_target_db, 0, "dBFS")}
    onchange={(v) => app.setSimple({ ...app.simple, loudness: v })}
  />
</section>

<style>
  .hero {
    display: grid;
    justify-items: center;
    gap: 2px;
    padding: 0 20px 8px;
  }
  .orb {
    width: 184px;
    height: 184px;
  }
  .state {
    text-align: center;
  }
  .label {
    margin: 0;
    font-size: 26px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .label[data-state="manual_mute"] {
    color: var(--manual);
  }
  .hint {
    margin: 0;
    color: var(--text-2);
  }
  .hero-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 10px;
  }
  .ab.on {
    color: var(--live);
    background: var(--surface-2);
  }
  .controls {
    display: grid;
    gap: 12px;
    padding: 12px 32px 20px;
    border-top: 1px solid var(--hairline);
  }
  .meters {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
    padding: 4px 32px 16px;
  }
</style>
