<script lang="ts">
  import { app } from "../lib/app.svelte";
  import CableInstall from "./CableInstall.svelte";
  import Icon from "./Icon.svelte";
  import Meter from "./Meter.svelte";
  import MicProblem from "./MicProblem.svelte";
  import Orb from "./Orb.svelte";

  const STEPS = ["Welcome", "Virtual cable", "Microphone", "Calibrate", "Your call app"] as const;
  let step = $state(0);
  let heading = $state<HTMLHeadingElement>();
  const cableMissing = $derived(app.status?.vb_cable_missing ?? false);
  // Setup jumps straight into calibrating at step 3 and moves on once it succeeds.
  const calibratedAt = app.calibrations;
  const calibrated = $derived(app.calibrations > calibratedAt);
  $effect(() => {
    if (calibrated && step === 3) go(4);
  });

  function go(n: number) {
    step = n;
    queueMicrotask(() => heading?.focus());
  }
  async function finish() {
    await app.saveSettings({ onboarded: true });
  }
</script>

<main class="onb" aria-labelledby="onb-h">
  <ol class="dots" aria-label="Setup progress">
    {#each STEPS as s, i (s)}
      <li
        class:done={i < step}
        class:on={i === step}
        aria-current={i === step ? "step" : undefined}
      >
        <span class="visually-hidden">{s}{i < step ? " (done)" : ""}</span>
      </li>
    {/each}
  </ol>

  {#if step === 0}
    <div class="orb"><Orb size={180} /></div>
    <h2 id="onb-h" tabindex="-1" bind:this={heading}>Sound clear in every call</h2>
    <p>
      Resona removes background noise with on-device AI, mutes you automatically when you stop
      talking, and gives your voice a broadcast polish — for Teams, Zoom, Meet and anything else.
    </p>
    <ul>
      <li><Icon name="sparkle" size={16} /> Everything runs on this PC. No account, no upload.</li>
      <li><Icon name="mic" size={16} /> Under 35 ms of delay — nobody will notice.</li>
    </ul>
    <div class="nav"><button class="btn primary" onclick={() => go(1)}>Get started</button></div>
  {:else if step === 1}
    <h2 id="onb-h" tabindex="-1" bind:this={heading}>Connect to your call apps</h2>
    {#if cableMissing}
      <p>
        Resona sends your cleaned-up voice through <strong>VB-CABLE</strong>, a free virtual audio
        cable. One click downloads it from VB-Audio and opens their installer.
      </p>
      <div class="status warn">
        <Icon name="alert" /> VB-CABLE isn't installed yet.
      </div>
      <CableInstall />
      <div class="nav">
        <button class="btn ghost" onclick={() => go(0)}>Back</button>
        <button class="btn" onclick={() => go(2)}>Continue</button>
      </div>
    {:else}
      <p>VB-CABLE is installed. Resona will play your processed voice into it.</p>
      <div class="status ok" role="status"><Icon name="check" /> VB-CABLE found</div>
      <div class="nav">
        <button class="btn ghost" onclick={() => go(0)}>Back</button>
        <button class="btn primary" onclick={() => go(2)}>Continue</button>
      </div>
    {/if}
  {:else if step === 2}
    <h2 id="onb-h" tabindex="-1" bind:this={heading}>Pick your microphone</h2>
    <label for="onb-mic">Microphone</label>
    <select
      id="onb-mic"
      value={app.settings.capture_id ?? ""}
      onchange={(e) => app.setCaptureDevice(e.currentTarget.value || null)}
    >
      <option value="">Windows default (communications)</option>
      {#each app.devices as d (d.id)}<option value={d.id}>{d.name}</option>{/each}
    </select>
    <p>Say something — the bar should move.</p>
    <Meter label="Your mic" rmsDb={app.meters.in_rms_db} peakDb={app.meters.in_peak_db} />
    <MicProblem />
    <div class="nav">
      <button class="btn ghost" onclick={() => go(1)}>Back</button>
      <button
        class="btn primary"
        onclick={() => {
          go(3);
          app.dialog = "calibrate";
        }}>Continue</button
      >
    </div>
  {:else if step === 3}
    <h2 id="onb-h" tabindex="-1" bind:this={heading}>Calibrate for your room</h2>
    <p>
      About ten seconds: Resona listens to the room, then to you reading one sentence, so auto-mute
      opens for your voice and ignores the background. You can redo it any time with Recalibrate.
    </p>
    <div class="nav">
      <button class="btn ghost" onclick={() => go(4)}>Skip</button>
      <button class="btn primary" onclick={() => (app.dialog = "calibrate")}>Calibrate</button>
    </div>
  {:else}
    <h2 id="onb-h" tabindex="-1" bind:this={heading}>Choose Resona in your call app</h2>
    <p>In Teams, Zoom or Meet, set the <strong>microphone</strong> to:</p>
    <div class="device">{app.callMic} (VB-Audio Virtual Cable)</div>
    <ul class="tips">
      <li>
        <strong>Teams:</strong> Settings → Devices → Microphone. Set Noise suppression to
        <em>Low</em> — Resona already did the work.
      </li>
      <li><strong>Zoom:</strong> Settings → Audio → Microphone. Suppress background noise: Low.</li>
      <li><strong>Meet:</strong> ⋮ → Settings → Audio → Microphone.</li>
    </ul>
    <p class="small">
      Press <kbd>{app.settings.hotkey_mute.replace(/\+/g, " ")}</kbd> to mute from anywhere.
    </p>
    <div class="nav">
      <button class="btn ghost" onclick={() => go(3)}>Back</button>
      <button class="btn primary" onclick={finish}>Finish</button>
    </div>
  {/if}
</main>

<style>
  .onb {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 440px;
    height: 100%;
    margin: 0 auto;
    padding: 28px 28px 24px;
    overflow-y: auto;
  }
  .dots {
    display: flex;
    gap: 6px;
    list-style: none;
    margin: 0 0 8px;
    padding: 0;
  }
  .dots li {
    width: 24px;
    height: 4px;
    border-radius: 999px;
    background: var(--surface-3);
  }
  .dots li.done {
    background: var(--hold);
  }
  .dots li.on {
    background: var(--live);
  }
  .orb {
    align-self: center;
  }
  h2 {
    font-size: 28px;
    letter-spacing: -0.01em;
    line-height: 1.15;
  }
  h2:focus {
    outline: none;
  }
  p {
    margin: 0;
    color: var(--text-2);
    font-size: 15px;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
    color: var(--text-2);
  }
  ul li {
    display: flex;
    gap: 8px;
    align-items: flex-start;
  }
  .tips li {
    display: block;
  }
  label {
    font-weight: 500;
  }
  .status {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 10px 12px;
    border-radius: var(--radius-ctl);
    font-weight: 500;
  }
  .status.ok {
    color: var(--live);
    background: rgba(61, 219, 184, 0.08);
  }
  .status.warn {
    color: var(--warn);
    background: rgba(255, 181, 71, 0.1);
  }
  .device {
    padding: 12px 14px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
    font-weight: 600;
  }
  .small {
    font-size: 13px;
  }
  kbd {
    font: inherit;
    padding: 2px 6px;
    border-radius: 6px;
    background: var(--surface-2);
  }
  .nav {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: auto;
    padding-top: 12px;
  }
</style>
