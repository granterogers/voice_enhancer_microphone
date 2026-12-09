<script lang="ts">
  import { app } from "../lib/app.svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import Toggle from "./Toggle.svelte";

  const rec = $derived(app.status?.recording ?? "idle");
  let which = $state<"before" | "after">("after");

  // The recording lives in memory only while this panel is open (docs/PRIVACY.md).
  $effect(() => () => void app.bridge?.discardRecording());
</script>

<Dialog title="Hear yourself" onclose={() => (app.dialog = null)}>
  <p>
    Record 10 seconds, then play it back exactly as your call hears it — or as it was before Resona,
    to compare. Plays through your default speakers or headphones; nothing is saved.
  </p>
  <div class="row">
    <button class="btn" disabled={rec === "recording"} onclick={() => app.bridge?.recordStart()}>
      <Icon name="record" />
      {rec === "recording" ? "Recording… talk now" : "Record 10 s"}
    </button>
  </div>
  {#if rec === "ready" || rec === "playing"}
    <div class="row" role="radiogroup" aria-label="Version to play">
      <button
        role="radio"
        class="seg"
        aria-checked={which === "before"}
        onclick={() => (which = "before")}>Before</button
      >
      <button
        role="radio"
        class="seg"
        aria-checked={which === "after"}
        onclick={() => (which = "after")}>After</button
      >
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
  <hr />
  <Toggle
    id="monitor"
    label="Live monitor"
    hint="Hear the processed mic live. Use headphones to avoid feedback."
    checked={app.status?.monitor ?? false}
    onchange={(v) => app.bridge?.setMonitor(v)}
  />
</Dialog>

<style>
  p {
    margin: 0;
    color: var(--text-2);
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .seg {
    height: 36px;
    padding: 0 14px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .seg[aria-checked="true"] {
    background: var(--text);
    color: var(--bg);
  }
  hr {
    width: 100%;
    border: 0;
    border-top: 1px solid var(--hairline);
    margin: 0;
  }
</style>
