<script lang="ts">
  // One click to get VB-CABLE: Resona downloads VB-Audio's own pack from vb-audio.com, checks it
  // and opens VB-Audio's setup (Windows asks for permission; the user clicks "Install Driver").
  import { app } from "../lib/app.svelte";
  import Icon from "./Icon.svelte";

  let { compact = false }: { compact?: boolean } = $props();

  const CABLE_PAGE = "https://vb-audio.com/Cable/";
  const p = $derived(app.cable);
  const busy = $derived(p?.phase === "downloading" || p?.phase === "installer");
  const missing = $derived(app.status?.vb_cable_missing ?? true);

  const line = $derived.by(() => {
    switch (p?.phase) {
      case "downloading":
        return "Downloading VB-CABLE from vb-audio.com…";
      case "installer":
        return "Windows asks for permission — say Yes, then click “Install Driver” in VB-Audio's window.";
      case "finished":
        return missing
          ? "Almost there. If VB-CABLE isn't found within a minute, restart Windows (VB-Audio asks for that after installing)."
          : "VB-CABLE is installed.";
      case "declined":
        return "Install cancelled — Windows needs your permission to add the driver.";
      case "failed":
        return `Couldn't install automatically (${p.message ?? "unknown error"}). You can download it yourself instead.`;
      default:
        return "";
    }
  });
</script>

<div class="cable" class:compact>
  <div class="actions">
    <button class="btn" class:primary={!compact} disabled={busy} onclick={() => app.installCable()}>
      <Icon name="download" size={16} />
      {busy ? "Installing…" : p && p.phase !== "finished" ? "Try again" : "Install VB-CABLE"}
    </button>
    {#if p?.phase === "failed"}
      <button class="btn ghost" onclick={() => app.bridge?.openUrl(CABLE_PAGE)}>
        <Icon name="external" size={16} /> Download page
      </button>
    {/if}
  </div>
  {#if line}<p class="line" role="status">{line}</p>{/if}
  <p class="credit">
    VB-CABLE is donationware by VB-Audio Software <span class="nowrap"
      >(<button class="link" onclick={() => app.bridge?.openUrl(CABLE_PAGE)}
        >www.vb-cable.com</button
      >)</span
    >
    — all participations are welcome.
  </p>
</div>

<style>
  .cable {
    display: grid;
    gap: 8px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .compact .btn {
    height: 30px;
    padding: 0 10px;
    font-size: 12px;
  }
  .line {
    margin: 0;
    color: var(--text);
  }
  .credit {
    margin: 0;
    font-size: 11.5px;
    color: var(--text-2);
  }
  .nowrap {
    white-space: nowrap;
  }
  .link {
    border: 0;
    padding: 0;
    background: none;
    color: var(--text);
    text-decoration: underline;
    cursor: pointer;
    font: inherit;
  }
</style>
