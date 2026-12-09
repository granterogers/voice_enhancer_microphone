<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { joinApps } from "../lib/format";
  import Icon from "./Icon.svelte";

  const apps = $derived(app.status?.live_in.map((s) => s.app) ?? []);
  const live = $derived(apps.length > 0);
</script>

<header>
  <div class="brand">
    <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
      <defs>
        <linearGradient id="wm" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stop-color="#3DDBB8" />
          <stop offset="1" stop-color="#5B8CFF" />
        </linearGradient>
      </defs>
      <circle cx="12" cy="12" r="9" fill="url(#wm)" />
      <path
        d="M7 12h1.5M10 9v6M13 7v10M16 10v4"
        stroke="#0B0D12"
        stroke-width="1.8"
        stroke-linecap="round"
      />
    </svg>
    <h1>Resona</h1>
  </div>
  <div class="pill" class:live role="status" aria-live="polite">
    <span class="dot" aria-hidden="true"></span>
    {#if live}
      Live in {joinApps(apps)}
    {:else}
      Not in a call
    {/if}
  </div>
  <div class="actions">
    <button
      class="icon-btn"
      class:active={app.settings.advanced}
      aria-pressed={app.settings.advanced}
      aria-label="Advanced controls"
      title="Advanced controls"
      onclick={() => app.saveSettings({ advanced: !app.settings.advanced })}
    >
      <Icon name="panel" />
    </button>
    <button
      class="icon-btn"
      aria-label="Settings"
      title="Settings"
      onclick={() => (app.dialog = "settings")}
    >
      <Icon name="settings" />
    </button>
  </div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 56px;
    padding: 0 12px 0 20px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  h1 {
    font-size: 15px;
    letter-spacing: -0.01em;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    height: 26px;
    padding: 0 10px;
    border-radius: 999px;
    background: var(--surface-1);
    border: 1px solid var(--hairline);
    color: var(--text-2);
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
    max-width: 210px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pill.live {
    color: var(--text);
    border-color: rgba(61, 219, 184, 0.35);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-3);
    flex: none;
  }
  .live .dot {
    background: var(--live);
    box-shadow: 0 0 0 3px rgba(61, 219, 184, 0.18);
  }
  .actions {
    display: flex;
    gap: 2px;
  }
  .icon-btn.active {
    color: var(--live);
  }
</style>
