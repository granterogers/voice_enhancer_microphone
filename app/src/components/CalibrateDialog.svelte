<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { fmtDb } from "../lib/format";
  import Dialog from "./Dialog.svelte";
  import Meter from "./Meter.svelte";
  import MicProblem from "./MicProblem.svelte";

  let started = $state(false);
  const phase = $derived(app.status?.calibration ?? "idle");
  const s = $derived(app.status);

  async function start() {
    started = true;
    await app.bridge?.startCalibration(false);
  }
  async function apply() {
    if (!app.bridge) return;
    app.params = await app.bridge.applyCalibration();
    app.notify("Calibrated for this room");
    app.dialog = null;
  }
</script>

<Dialog title="Calibrate for this room" onclose={() => (app.dialog = null)}>
  {#if !started || phase === "idle"}
    <p>
      Resona listens for six seconds: first to the room, then to you. It then knows how loud the
      background is and how loud you are, so auto-mute opens for you and not for the café.
    </p>
    <ol>
      <li>Stay quiet for 3 seconds.</li>
      <li>Then talk normally for 3 seconds — read the sentence that appears.</li>
    </ol>
  {:else if phase === "silence"}
    <p class="big" role="status">Stay quiet…</p>
    <p>Measuring the room's background noise.</p>
  {:else if phase === "speech"}
    <p class="big" role="status">Now talk normally</p>
    <blockquote>
      “The quick brown fox jumps over the lazy dog while I check my microphone.”
    </blockquote>
  {:else if phase === "done"}
    <p class="big" role="status">Done</p>
    <dl class="num">
      <dt>Room noise</dt>
      <dd>{fmtDb(s?.calib_floor_db, 1, "dBFS")}</dd>
      <dt>Your voice</dt>
      <dd>{fmtDb(s?.calib_talker_db, 1, "dBFS")}</dd>
      <dt>Suggested input trim</dt>
      <dd>{fmtDb(s?.calib_suggested_trim_db)}</dd>
    </dl>
  {/if}
  <Meter label="Your mic" rmsDb={app.meters.in_rms_db} peakDb={app.meters.in_peak_db} compact />
  <MicProblem />
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (app.dialog = null)}>Cancel</button>
    {#if phase === "done"}
      <button class="btn primary" onclick={apply}>Apply</button>
    {:else}
      <button class="btn primary" disabled={started && phase !== "idle"} onclick={start}
        >Start</button
      >
    {/if}
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
  }
  ol {
    margin: 0;
    padding-left: 20px;
    color: var(--text-2);
  }
  .big {
    font-size: 20px;
    font-weight: 600;
    color: var(--text);
  }
  blockquote {
    margin: 0;
    padding: 12px 14px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
    font-size: 15px;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 6px;
    margin: 0;
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
  }
</style>
