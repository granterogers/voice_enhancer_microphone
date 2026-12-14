<script lang="ts">
  import { app } from "../lib/app.svelte";
  import CableInstall from "./CableInstall.svelte";
  import Icon from "./Icon.svelte";

  const releasesUrl = "https://github.com/granterogers/voice_enhancer_microphone/releases/latest";
  const mic = $derived(app.devices.find((d) => d.id === app.settings.capture_id));
  // Without a headset the call app hears our output through the speakers; Speaker mode keeps its
  // echo canceller effective. Suggested only during a call, and only until dismissed.
  const speakerTip = $derived(
    app.settings.suggest_speaker_mode &&
      app.settings.active_preset !== "speaker" &&
      (app.status?.live_in.length ?? 0) > 0 &&
      !!mic &&
      !mic.is_headphones,
  );
  // There's no place picker on the main screen, so offer the way back once a headset is in use.
  const speakerOff = $derived(
    app.settings.active_preset === "speaker" && !!mic && mic.is_headphones,
  );
</script>

{#if app.status?.vb_cable_missing}
  <div class="banner" role="alert">
    <Icon name="alert" />
    <div>
      <strong>VB-CABLE isn't installed.</strong>
      Resona needs this free virtual cable to reach Teams, Zoom and Meet.
      <div class="install"><CableInstall compact /></div>
    </div>
  </div>
{:else if app.status?.mic_silent}
  <div class="banner" role="alert">
    <Icon name="alert" />
    <div>
      <strong>Your mic is sending pure silence.</strong>
      Windows may be blocking it (Settings → Privacy &amp; security → Microphone → Let desktop apps access
      your microphone), or the mic is muted.
      <button class="link" onclick={() => app.bridge?.openUrl("ms-settings:privacy-microphone")}
        >Open microphone settings</button
      >
    </div>
  </div>
{:else if app.status?.error}
  <div class="banner" role="alert">
    <Icon name="alert" />
    <div>{app.status.error}</div>
  </div>
{:else if app.cableView?.needs_admin && app.settings.tidy_cable}
  <div class="banner info" role="status">
    <Icon name="mic" />
    <div>
      Show VB-CABLE as <strong>Resona Microphone</strong> in call apps, and switch off its unused
      16-channel speaker? Windows asks for permission once.
      <button class="link" disabled={app.cableView.busy} onclick={() => app.tidyCable()}
        >Rename it</button
      >
      ·
      <button class="link" onclick={() => app.saveSettings({ tidy_cable: false })}
        >Keep VB-CABLE's names</button
      >
    </div>
  </div>
{:else if app.update?.ready}
  <div class="banner info" role="status">
    <Icon name="download" />
    <div>
      Resona {app.update.version} is installed and starts next time.
      <button class="link" onclick={() => app.bridge?.restartForUpdate()}>Restart now</button>
    </div>
  </div>
{:else if app.update}
  <div class="banner info" role="status">
    <Icon name="download" />
    <div>
      Resona {app.update.version} is available.
      <button class="link" onclick={() => app.bridge?.openUrl(releasesUrl)}>Get it</button>
    </div>
  </div>
{:else if speakerTip}
  <div class="banner info" role="status">
    <Icon name="headphones" />
    <div>
      Not wearing a headset? <strong>Speaker mode</strong> keeps your call app's echo cancelling
      working.
      <button class="link" onclick={() => app.applyPreset("speaker")}>Use Speaker mode</button>
      ·
      <button class="link" onclick={() => app.saveSettings({ suggest_speaker_mode: false })}
        >Don't suggest again</button
      >
    </div>
  </div>
{:else if speakerOff}
  <div class="banner info" role="status">
    <Icon name="headphones" />
    <div>
      You're on a headset, so <strong>Speaker mode</strong> isn't needed.
      <button class="link" onclick={() => app.applyPreset("quiet-room")}>Turn it off</button>
    </div>
  </div>
{/if}

<style>
  .banner {
    display: flex;
    gap: 10px;
    margin: 0 16px 8px;
    padding: 10px 12px;
    border-radius: var(--radius-ctl);
    background: rgba(255, 181, 71, 0.1);
    border: 1px solid rgba(255, 181, 71, 0.35);
    color: var(--warn);
    font-size: 12px;
  }
  .banner div {
    color: var(--text);
  }
  .install {
    margin-top: 8px;
  }
  .banner.info {
    background: rgba(91, 140, 255, 0.08);
    border-color: rgba(91, 140, 255, 0.3);
    color: var(--live-2);
  }
  .info .link {
    color: var(--focus);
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
