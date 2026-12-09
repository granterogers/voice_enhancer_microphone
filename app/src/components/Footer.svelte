<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { fmtMs, fmtPct } from "../lib/format";

  const s = $derived(app.status);
  const total = $derived((s?.latency_ms ?? 0) + (s?.io_latency_ms ?? 0));
</script>

<footer class="num">
  <span class="route" title="{s?.capture_name} → {s?.render_name || 'VB-CABLE missing'}">
    {s?.capture_name ?? "—"} → {s?.render_name ? "CABLE" : "no CABLE"}
  </span>
  <span title="Engine {fmtMs(s?.latency_ms ?? 0)} + device buffers {fmtMs(s?.io_latency_ms ?? 0)}"
    >{fmtMs(total, 0)}</span
  >
  <span title="Share of one CPU core used by audio processing"
    >CPU {fmtPct(s?.cpu_load ?? 0, 1)}</span
  >
</footer>

<style>
  footer {
    display: flex;
    gap: 14px;
    align-items: center;
    height: 36px;
    padding: 0 20px;
    border-top: 1px solid var(--hairline);
    color: var(--text-3);
    font-size: 12px;
  }
  .route {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
