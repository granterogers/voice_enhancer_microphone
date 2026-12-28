<script lang="ts">
  // Calibrate starts the moment this opens: 3 s of quiet (the sentences are already on screen, so
  // you can read ahead), then it waits for your first word and listens until you've stopped
  // talking (a second of quiet after at least 2.5 s; 15 s at most), then applies the result and
  // closes by itself. No Start or Apply buttons. What you read also teaches Resona your voice.
  import { onMount } from "svelte";
  import { app } from "../lib/app.svelte";
  import Dialog from "./Dialog.svelte";
  import Meter from "./Meter.svelte";
  import MicProblem from "./MicProblem.svelte";

  const SENTENCE =
    "The quick brown fox jumps over the lazy dog while I check my microphone. This is how I sound on my calls.";

  const phase = $derived(app.status?.calibration ?? "idle");
  const progress = $derived(app.status?.calib_progress ?? 0);
  /** This run has been seen in progress (so a "done" from an earlier run isn't taken for it). */
  let running = $state(false);
  let unheard = $state(false);
  let finishing = false;

  async function start() {
    unheard = false;
    running = false;
    finishing = false;
    await app.bridge?.startCalibration(false);
  }

  $effect(() => {
    if (phase === "silence" || phase === "speech") running = true;
    else if (phase === "done" && running && !finishing) {
      finishing = true;
      void finish();
    }
  });

  async function finish() {
    if (!app.bridge) return;
    const heard = app.status?.calib_talker_db != null;
    app.params = await app.bridge.applyCalibration(); // the room is measured either way
    running = false;
    if (heard) {
      app.calibrations += 1;
      app.notify("Calibrated for this room");
      app.dialog = null;
    } else {
      unheard = true;
    }
  }

  onMount(() => {
    void start();
  });

  const quiet = $derived(!running || phase === "silence");
  const waiting = $derived(phase === "speech" && progress === 0);
  const secsLeft = $derived(Math.max(1, Math.ceil(3 * (1 - progress))));
</script>

<Dialog title="Calibrate for this room" onclose={() => (app.dialog = null)}>
  {#if unheard}
    <p class="big" role="status">I didn't hear you</p>
    <p>
      The room is measured, but your voice didn't come through. Check the mic level below, then try
      again.
    </p>
  {:else if quiet}
    <p class="big" role="status">Stay quiet… <span class="num count">{secsLeft}</span></p>
    <p>Measuring the room. Next, read this out loud:</p>
  {:else if waiting}
    <p class="big" role="status">Now read this out loud</p>
  {:else}
    <p class="big" role="status">{progress >= 0.95 ? "Finish, then pause…" : "Keep reading…"}</p>
    <p>I'll finish when you stop talking.</p>
  {/if}
  {#if !unheard}
    <blockquote class:dim={quiet}>“{SENTENCE}”</blockquote>
    <div
      class="bar"
      role="progressbar"
      aria-label={quiet ? "Measuring the room" : "Listening to your voice"}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(progress * 100)}
    >
      <span style:width="{progress * 100}%"></span>
    </div>
  {/if}
  <Meter label="Your mic" rmsDb={app.meters.in_rms_db} peakDb={app.meters.in_peak_db} compact />
  <MicProblem />
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (app.dialog = null)}
      >{unheard ? "Close" : "Cancel"}</button
    >
    {#if unheard}
      <button class="btn primary" onclick={start}>Try again</button>
    {/if}
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
  }
  .big {
    font-size: 20px;
    font-weight: 600;
    color: var(--text);
  }
  .count {
    color: var(--text-3);
    font-weight: 500;
  }
  blockquote {
    margin: 0;
    padding: 12px 14px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
    font-size: 16px;
    line-height: 1.5;
    color: var(--text);
    transition: opacity var(--t-med) var(--ease);
  }
  blockquote.dim {
    opacity: 0.7;
  }
  .bar {
    height: 6px;
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: linear-gradient(90deg, var(--live), var(--live-2));
    transition: width 200ms linear;
  }
</style>
