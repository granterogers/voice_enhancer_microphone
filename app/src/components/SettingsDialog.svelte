<script lang="ts">
  import { app } from "../lib/app.svelte";
  import Dialog from "./Dialog.svelte";
  import HotkeyInput from "./HotkeyInput.svelte";
  import Icon from "./Icon.svelte";
  import Toggle from "./Toggle.svelte";

  const s = $derived(app.settings);
  let newSsid = $state(app.status?.ssid ?? "");
  let newPreset = $state(app.settings.active_preset);
  let exported = $state<string | null>(null);
  const knowsVoice = $derived(
    !!app.status?.voice_id.learned || !!app.status?.voice_id.learned_elsewhere,
  );

  $effect(() => {
    void app.refreshDevices();
    app.refreshCable();
  });

  function addRule() {
    const ssid = newSsid.trim();
    if (!ssid) return;
    const rules = s.ssid_rules.filter((r) => r.ssid !== ssid);
    rules.push({ ssid, preset_id: newPreset });
    void app.saveSettings({ ssid_rules: rules });
    newSsid = "";
  }
  /** "5 min ago" for the update line; refreshed every 30 s while Settings is open. */
  let now = $state(Date.now());
  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(t);
  });
  function ago(secs: number | null): string {
    if (secs == null) return "";
    const m = Math.round((now / 1000 - secs) / 60);
    if (m < 1) return "just now";
    if (m < 60) return `${m} min ago`;
    const h = Math.round(m / 60);
    return h < 24 ? `${h} h ago` : `${Math.round(h / 24)} d ago`;
  }
  const updateLine = $derived.by(() => {
    const c = app.updateCheck;
    const u = app.update;
    if (c.outcome === "checking") return "Checking GitHub for updates…";
    if (u?.ready) return `Resona ${u.version} is installed and starts next time.`;
    if (u) return `Resona ${u.version} is available.`;
    if (c.outcome === "up_to_date")
      return `You're up to date (Resona ${app.version}) · checked ${ago(c.checked_at)}.`;
    if (c.outcome === "failed")
      return `Couldn't reach GitHub (checked ${ago(c.checked_at)}). Resona tries again shortly.`;
    return s.auto_update
      ? "First check runs shortly after start-up."
      : "Automatic updates are off.";
  });
  const cableLine = $derived.by(() => {
    const c = app.cableView;
    if (!c) return "";
    if (c.busy) return "Updating VB-CABLE's names…";
    if (c.error) return `Couldn't rename VB-CABLE: ${c.error}`;
    if (c.tidy)
      return "If a call app still lists “CABLE Output”, pick “Resona Microphone” there once.";
    if (s.tidy_cable && c.needs_admin) return "Windows needs your permission to rename VB-CABLE.";
    return "VB-CABLE keeps its own names: pick “CABLE Output” in call apps.";
  });
  const presetName = (id: string) => app.presets.find((p) => p.id === id)?.name ?? id;
</script>

<Dialog title="Settings" wide onclose={() => (app.dialog = null)}>
  <section>
    <h3>Microphone</h3>
    <div class="field">
      <label for="set-mic">Input device</label>
      <select
        id="set-mic"
        value={s.capture_id ?? ""}
        onchange={(e) => app.setCaptureDevice(e.currentTarget.value || null)}
      >
        <option value="">Windows default (communications)</option>
        {#each app.devices as d (d.id)}
          <option value={d.id}>{d.name}{d.is_default ? " — default" : ""}</option>
        {/each}
      </select>
    </div>
    <div class="row">
      <button class="btn" onclick={() => (app.dialog = "calibrate")}>
        <Icon name="target" /> Calibrate for this room…
      </button>
    </div>
    <Toggle
      id="set-speaker"
      label="Suggest Speaker mode without headphones"
      checked={s.suggest_speaker_mode}
      onchange={(v) => app.saveSettings({ suggest_speaker_mode: v })}
    />
    {#if app.cableView?.installed}
      <Toggle
        id="set-cable"
        label="Call apps show “Resona Microphone”"
        hint="Renames VB-CABLE's microphone (normally “CABLE Output”) and switches off its unused 16-channel speaker. Turn off to give VB-CABLE its own names back."
        checked={s.tidy_cable}
        onchange={(v) => app.saveSettings({ tidy_cable: v })}
      />
      <div class="row">
        <span class="muted small grow" role="status">{cableLine}</span>
        {#if app.cableView.needs_admin && s.tidy_cable}
          <button class="btn" disabled={app.cableView.busy} onclick={() => app.tidyCable()}
            >Rename now</button
          >
        {/if}
      </div>
    {/if}
  </section>

  <section>
    <h3>Shortcuts</h3>
    <HotkeyInput
      id="hk-mute"
      label="Mute / unmute"
      value={s.hotkey_mute}
      onchange={(v) => app.saveSettings({ hotkey_mute: v })}
    />
    <HotkeyInput
      id="hk-bypass"
      label="Compare with raw mic"
      value={s.hotkey_bypass}
      onchange={(v) => app.saveSettings({ hotkey_bypass: v })}
    />
  </section>

  <section>
    <h3>Start-up</h3>
    <Toggle
      id="set-autostart"
      label="Start with Windows"
      checked={s.autostart}
      onchange={(v) => app.saveSettings({ autostart: v })}
    />
    <Toggle
      id="set-min"
      label="Start in the tray"
      checked={s.start_minimized}
      onchange={(v) => app.saveSettings({ start_minimized: v })}
    />
    <Toggle
      id="set-tray"
      label="Closing the window keeps Resona running"
      checked={s.close_to_tray}
      onchange={(v) => app.saveSettings({ close_to_tray: v })}
    />
  </section>

  <section>
    <h3>Presets by Wi-Fi network</h3>
    <p class="muted">
      Switch preset automatically when you join a network.
      {#if app.status?.ssid}You're on <strong>{app.status.ssid}</strong>.{/if}
    </p>
    {#if s.ssid_rules.length}
      <ul class="rules">
        {#each s.ssid_rules as r (r.ssid)}
          <li>
            <Icon name="wifi" size={16} />
            <span class="grow">{r.ssid} → {presetName(r.preset_id)}</span>
            <button
              class="icon-btn"
              aria-label="Remove rule for {r.ssid}"
              onclick={() =>
                app.saveSettings({ ssid_rules: s.ssid_rules.filter((x) => x.ssid !== r.ssid) })}
            >
              <Icon name="trash" size={16} />
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <div class="row">
      <label class="visually-hidden" for="ssid-name">Network name</label>
      <input id="ssid-name" type="text" placeholder="Network name" bind:value={newSsid} />
      <label class="visually-hidden" for="ssid-preset">Preset</label>
      <select id="ssid-preset" bind:value={newPreset}>
        {#each app.presets as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
      </select>
      <button class="btn" onclick={addRule} disabled={!newSsid.trim()}>
        <Icon name="plus" size={16} /> Add
      </button>
    </div>
  </section>

  <section>
    <h3>Privacy</h3>
    <p class="muted">
      All audio is processed on this PC. Resona never records to disk, uploads audio or sends
      telemetry.
    </p>
    <Toggle
      id="set-updates"
      label="Update automatically"
      hint="Checks GitHub every hour for the latest release and installs it in the background; Resona switches to it when you're not in a call. Nothing about you or your audio is sent."
      checked={s.auto_update}
      onchange={(v) => app.saveSettings({ auto_update: v })}
    />
    <div class="row update">
      <span class="muted small grow" role="status">{updateLine}</span>
      {#if app.update?.ready}
        <button class="btn" onclick={() => app.bridge?.restartForUpdate()}>Restart now</button>
      {:else}
        <button
          class="btn"
          disabled={app.updateCheck.outcome === "checking"}
          onclick={() => app.bridge?.checkUpdatesNow()}>Check now</button
        >
      {/if}
    </div>
    <div class="row">
      <button
        class="btn"
        onclick={async () => (exported = (await app.bridge?.exportDiagnostics()) ?? null)}
      >
        <Icon name="download" /> Export diagnostics
      </button>
      {#if exported}<span class="muted small" role="status">Saved to {exported}</span>{/if}
    </div>
    <p class="muted small">Diagnostics contain settings, device names and timings — never audio.</p>
    <div class="row">
      <span class="muted small grow" id="forget-hint">
        {#if knowsVoice}
          For “Only my voice”, Resona keeps a voiceprint for each mic: 512 numbers that describe how
          you sound. It can't be turned back into audio and never leaves this PC.
        {:else}
          Resona doesn't know your voice yet. Calibrating or a voice check teaches it, for “Only my
          voice”.
        {/if}
      </span>
      <button
        class="btn"
        aria-describedby="forget-hint"
        disabled={!knowsVoice}
        onclick={async () => {
          await app.bridge?.forgetVoice();
          app.notify("Resona forgot your voice");
        }}>Forget my voice</button
      >
    </div>
  </section>

  <section>
    <h3>Expert</h3>
    <Toggle
      id="set-expert"
      label="Show expert controls"
      hint="Every stage of the sound chain (filters, gate, compressor and more) in a side panel, plus all presets. Widen the window to see it."
      checked={s.advanced}
      onchange={(v) => app.saveSettings({ advanced: v })}
    />
  </section>

  <section>
    <h3>About</h3>
    <p class="muted num">Resona {app.version}</p>
    <div class="row">
      <button class="btn ghost" onclick={() => app.saveSettings({ onboarded: false })}
        >Run setup again</button
      >
    </div>
  </section>
</Dialog>

<style>
  section {
    display: grid;
    gap: 12px;
    padding-bottom: 16px;
    border-bottom: 1px solid var(--hairline);
  }
  section:last-child {
    border-bottom: 0;
  }
  h3 {
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .field {
    display: grid;
    gap: 6px;
  }
  .field select {
    width: 100%;
  }
  .field label {
    font-weight: 500;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .row input {
    flex: 1 1 120px;
  }
  .row select {
    flex: 1 1 100px;
  }
  .muted {
    margin: 0;
    color: var(--text-2);
  }
  .small {
    font-size: 12px;
    color: var(--text-3);
  }
  .rules {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }
  .rules li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-left: 8px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
    color: var(--text-2);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
