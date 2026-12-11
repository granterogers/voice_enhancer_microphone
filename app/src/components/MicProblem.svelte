<script lang="ts">
  // Why the mic meter isn't moving, when Resona can tell: Windows blocking the microphone (pure
  // digital silence), or the audio engine not running at all.
  import { app } from "../lib/app.svelte";
  import Icon from "./Icon.svelte";

  const PRIVACY = "ms-settings:privacy-microphone";
  const silent = $derived(app.status?.mic_silent ?? false);
  const stopped = $derived(!!app.status && !app.status.running && !!app.status.error);
</script>

{#if silent}
  <div class="problem" role="alert">
    <Icon name="alert" />
    <div>
      <strong>Your mic is sending pure silence.</strong>
      Windows may be blocking it: open <em>Settings → Privacy &amp; security → Microphone</em> and
      turn on <em>Let desktop apps access your microphone</em>. Also check the mic isn't muted or
      unplugged, or pick another one.
      <button class="link" onclick={() => app.bridge?.openUrl(PRIVACY)}
        >Open microphone settings</button
      >
    </div>
  </div>
{:else if stopped}
  <div class="problem" role="alert">
    <Icon name="alert" />
    <div>
      <strong>Resona can't open your microphone.</strong>
      {app.status?.error}
    </div>
  </div>
{/if}

<style>
  .problem {
    display: flex;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--radius-ctl);
    background: rgba(255, 181, 71, 0.1);
    border: 1px solid rgba(255, 181, 71, 0.35);
    color: var(--warn);
    font-size: 13px;
  }
  .problem :global(svg) {
    flex: none;
  }
  .problem div {
    color: var(--text);
  }
  .link {
    border: 0;
    padding: 0;
    background: none;
    color: var(--warn);
    font-weight: 600;
    text-decoration: underline;
    cursor: pointer;
  }
</style>
