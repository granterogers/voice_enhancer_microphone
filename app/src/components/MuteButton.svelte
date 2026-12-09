<script lang="ts">
  import { app } from "../lib/app.svelte";
  import Icon from "./Icon.svelte";
</script>

<button
  class="mute"
  class:muted={app.muted}
  aria-pressed={app.muted}
  onclick={() => app.toggleMute()}
>
  <Icon name={app.muted ? "mic-off" : "mic"} />
  <span>{app.muted ? "Unmute" : "Mute"}</span>
  <kbd>{app.settings.hotkey_mute.replace(/\+/g, " ")}</kbd>
</button>

<style>
  .mute {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 40px;
    padding: 0 16px;
    border-radius: 999px;
    border: 1px solid var(--hairline-2);
    background: var(--surface-1);
    font-weight: 600;
    cursor: pointer;
    transition:
      background var(--t-fast) var(--ease),
      border-color var(--t-fast) var(--ease);
  }
  .mute:hover {
    background: var(--surface-2);
  }
  .mute.muted {
    border-color: var(--manual);
    color: var(--manual);
    background: rgba(255, 90, 106, 0.08);
  }
  kbd {
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    color: var(--text-2);
    padding: 2px 6px;
    border-radius: 6px;
    background: var(--surface-2);
  }
</style>
