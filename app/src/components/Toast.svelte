<script lang="ts">
  import { app } from "../lib/app.svelte";
</script>

<div class="toast-region" role="status" aria-live="polite">
  {#if app.toast}<div class="toast">{app.toast}</div>{/if}
</div>

<style>
  .toast-region {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 48px;
    display: flex;
    justify-content: center;
    pointer-events: none;
  }
  .toast {
    padding: 8px 14px;
    border-radius: 999px;
    background: var(--text);
    color: var(--bg);
    font-weight: 500;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
  }
</style>
