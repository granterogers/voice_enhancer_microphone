<script lang="ts">
  import { untrack } from "svelte";
  import { fmtDb, meterPos } from "../lib/format";

  let {
    label,
    rmsDb,
    peakDb,
    compact = false,
    numbers = true,
  }: {
    label: string;
    rmsDb: number;
    peakDb: number;
    compact?: boolean;
    /** Show the dBFS readout (expert); the bar alone is enough for everyone else. */
    numbers?: boolean;
  } = $props();

  // Peak hold: 1.2 s, then fall at 20 dB/s.
  let held = $state(-120);
  let heldAt = 0;
  $effect(() => {
    const p = peakDb;
    untrack(() => {
      const now = performance.now();
      if (p >= held) {
        held = p;
        heldAt = now;
      } else if (now - heldAt > 1200) {
        held = Math.max(p, held - 0.66);
      }
    });
  });
</script>

<div class="meter" class:compact>
  <div class="row">
    <span class="label">{label}</span>
    {#if numbers}<span class="value num">{fmtDb(rmsDb, 0, "dBFS")}</span>{/if}
  </div>
  <div
    class="track"
    role="meter"
    aria-label="{label} level"
    aria-valuemin={-60}
    aria-valuemax={0}
    aria-valuenow={Math.round(Math.max(-60, Math.min(0, rmsDb)))}
    aria-valuetext={fmtDb(rmsDb, 0, "dBFS")}
  >
    <div class="fill" style:clip-path="inset(0 {100 - meterPos(rmsDb) * 100}% 0 0)"></div>
    <div class="peak" style:left="{meterPos(held) * 100}%"></div>
    <div class="ticks" aria-hidden="true">
      {#each [-48, -36, -24, -18, -12, -6] as t (t)}
        <i style:left="{meterPos(t) * 100}%"></i>
      {/each}
    </div>
  </div>
</div>

<style>
  .meter {
    display: grid;
    gap: 6px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
  }
  .label {
    color: var(--text-2);
  }
  .value {
    color: var(--text-3);
  }
  .track {
    position: relative;
    height: 8px;
    border-radius: 999px;
    background: var(--surface-2);
    overflow: hidden;
  }
  .compact .track {
    height: 6px;
  }
  .fill {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      var(--live) 0%,
      #b6f09c 75%,
      var(--warn) 92%,
      var(--manual) 95%
    );
    background-size: 100% 100%;
    border-radius: 999px;
    transition: clip-path 60ms linear;
  }
  .peak {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--text);
    opacity: 0.8;
  }
  .ticks i {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: rgba(11, 13, 18, 0.55);
  }
</style>
