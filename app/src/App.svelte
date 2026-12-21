<script lang="ts">
  import { onMount } from "svelte";
  import { app } from "./lib/app.svelte";
  import { getBridge } from "./lib/bridge";
  import AdvancedPanel from "./components/AdvancedPanel.svelte";
  import Banner from "./components/Banner.svelte";
  import CalibrateDialog from "./components/CalibrateDialog.svelte";
  import Footer from "./components/Footer.svelte";
  import Header from "./components/Header.svelte";
  import HearDialog from "./components/HearDialog.svelte";
  import Onboarding from "./components/Onboarding.svelte";
  import SavePresetDialog from "./components/SavePresetDialog.svelte";
  import SettingsDialog from "./components/SettingsDialog.svelte";
  import SimpleView from "./components/SimpleView.svelte";
  import Toast from "./components/Toast.svelte";
  import VoiceCheckDialog from "./components/VoiceCheckDialog.svelte";

  onMount(async () => {
    await app.init(await getBridge());
  });

  // In the browser (no global hotkey), M toggles mute and B compares while the window has focus.
  function onkeydown(e: KeyboardEvent) {
    if (app.dialog || !app.ready || !app.settings.onboarded) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "SELECT")) return;
    if (e.ctrlKey && e.altKey && e.code === "KeyM") {
      e.preventDefault();
      void app.toggleMute();
    } else if (e.ctrlKey && e.altKey && e.code === "KeyB") {
      e.preventDefault();
      void app.toggleBypass();
    }
  }
</script>

<svelte:window {onkeydown} />

{#if app.error}
  <main class="fatal" role="alert">
    <h1>Resona couldn't start</h1>
    <p>{app.error}</p>
  </main>
{:else if !app.ready}
  <main class="loading" aria-busy="true"><span class="visually-hidden">Loading…</span></main>
{:else if !app.settings.onboarded}
  <Onboarding />
{:else}
  <div class="shell" class:advanced={app.settings.advanced}>
    <div class="main">
      <Header />
      <Banner />
      <main class="content">
        <SimpleView />
      </main>
      <Footer />
    </div>
    {#if app.settings.advanced}<AdvancedPanel />{/if}
  </div>
{/if}

{#if app.dialog === "settings"}<SettingsDialog />{/if}
{#if app.dialog === "calibrate"}<CalibrateDialog />{/if}
{#if app.dialog === "hear"}<HearDialog />{/if}
{#if app.dialog === "voice-check"}<VoiceCheckDialog />{/if}
{#if app.dialog === "save-preset"}<SavePresetDialog />{/if}
<Toast />

<style>
  .shell {
    display: flex;
    height: 100%;
  }
  .main {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 440px;
    min-width: 0;
    height: 100%;
    margin: 0 auto;
  }
  .advanced .main {
    margin: 0;
    flex: none;
    width: 440px;
  }
  .content {
    flex: 1;
    overflow-y: auto;
    min-height: 0;
  }
  .fatal {
    padding: 32px;
  }
  .fatal p {
    color: var(--text-2);
    user-select: text;
  }
</style>
