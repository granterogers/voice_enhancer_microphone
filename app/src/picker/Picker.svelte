<script lang="ts">
  // The tray pop-up: pick the Windows default microphone and speakers, and set their volume.
  // Left-click Resona's tray icon to open it; Esc or clicking elsewhere closes it.
  import { onMount } from "svelte";
  import Icon, { type IconName } from "../components/Icon.svelte";
  import Meter from "../components/Meter.svelte";
  import Slider from "../components/Slider.svelte";
  import { gateLabel } from "../lib/format";
  import { getPickerBridge, type PickerBridge } from "../lib/picker-bridge";
  import type {
    DeviceKind,
    HostStatus,
    PickerDevice,
    PickerLevels,
    PickerState,
    UiMeters,
  } from "../lib/types";

  let bridge: PickerBridge | null = null;
  let st = $state<PickerState | null>(null);
  let levels = $state<PickerLevels>({});
  let meters = $state<UiMeters | null>(null);
  let status = $state<HostStatus | null>(null);
  const gate = $derived(meters?.gate ?? "muted");
  const stateLabel = $derived(
    status && !status.running
      ? "Not running"
      : meters
        ? gateLabel(gate, status?.idle ?? false)
        : "Starting…",
  );
  let error = $state("");
  let busy = $state(false);
  let card: HTMLElement | undefined = $state();

  const KIND_ICON: Record<DeviceKind, IconName> = {
    resona: "sparkle",
    mic: "mic",
    headset: "headset",
    speakers: "speaker",
    headphones: "headphones",
  };

  const resonaIsDefault = $derived(st?.inputs.some((d) => d.kind === "resona" && d.is_default));

  function hint(d: PickerDevice): string {
    if (d.kind === "resona") return "For Teams, Zoom and Meet";
    if (resonaIsDefault && st?.input_volume?.device_id === d.id) return "Resona is listening here";
    return "";
  }

  /** Peak 0..1 → bar width; square root so ordinary speech fills a useful part of the bar. */
  const bar = (id: string) => Math.min(100, Math.sqrt(levels[id] ?? 0) * 100);
  const pct = (v: number) => `${Math.round(v * 100)}%`;

  async function run(f: () => Promise<PickerState | void>) {
    if (!bridge) return;
    busy = true;
    try {
      const next = await f();
      if (next) st = next;
      error = "";
    } catch (e) {
      error = String(e).replace(/^Error: /, "");
    } finally {
      busy = false;
    }
  }

  const refresh = () => run(() => bridge!.state());
  const pickIn = (d: PickerDevice) => !d.is_default && run(() => bridge!.pickInput(d.id));
  const pickOut = (d: PickerDevice) => !d.is_default && run(() => bridge!.pickOutput(d.id));

  function setLevel(which: "input_volume" | "output_volume", level: number) {
    const v = st?.[which];
    if (!v || !bridge) return;
    v.level = level;
    if (v.muted && level > 0) {
      v.muted = false;
      bridge.setMute(v.device_id, false).catch(() => {});
    }
    bridge.setVolume(v.device_id, level).catch((e) => (error = String(e)));
  }

  function toggleMute(which: "input_volume" | "output_volume") {
    const v = st?.[which];
    if (!v || !bridge) return;
    v.muted = !v.muted;
    bridge.setMute(v.device_id, v.muted).catch((e) => (error = String(e)));
  }

  // Listbox keys: arrows move between devices, Enter or Space picks the focused one (moving
  // focus doesn't switch devices, so arrowing past a mic never changes what Windows uses).
  function onKey(e: KeyboardEvent, d: PickerDevice, pick: (d: PickerDevice) => void) {
    const me = e.currentTarget as HTMLElement;
    const items = [...(me.parentElement?.querySelectorAll<HTMLElement>("[role=option]") ?? [])];
    const i = items.indexOf(me);
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: items.length - 1 }[e.key];
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      pick(d);
    } else if (to !== undefined) {
      e.preventDefault();
      items[Math.max(0, Math.min(items.length - 1, to))]?.focus();
    }
  }

  onMount(() => {
    let dead = false;
    const offs: Array<() => void> = [];
    getPickerBridge().then((b) => {
      if (dead) return;
      bridge = b;
      refresh();
      offs.push(b.onLevels((l) => (levels = l)));
      offs.push(b.onMeters((m) => (meters = m)));
      offs.push(b.onStatus((x) => (status = x)));
      offs.push(b.onOpened(() => refresh()));
    });
    // Devices come and go (a headset plugged in): re-read them while the picker has focus.
    const poll = setInterval(() => {
      if (document.hasFocus() && !busy) refresh();
    }, 2000);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") bridge?.hide();
    };
    window.addEventListener("keydown", onKey);
    // The window is sized to the card, so it grows and shrinks with the device lists.
    const ro = new ResizeObserver(() => {
      if (card) bridge?.fit(Math.ceil(card.getBoundingClientRect().height));
    });
    if (card) ro.observe(card);
    return () => {
      dead = true;
      clearInterval(poll);
      window.removeEventListener("keydown", onKey);
      ro.disconnect();
      offs.forEach((f) => f());
    };
  });
</script>

{#snippet deviceList(id: string, list: PickerDevice[], pick: (d: PickerDevice) => void)}
  <div class="list" role="listbox" aria-labelledby={id}>
    {#each list as d (d.id)}
      {@const h = hint(d)}
      <div
        class="dev"
        class:on={d.is_default}
        class:resona={d.kind === "resona"}
        role="option"
        aria-selected={d.is_default}
        aria-label="{d.name}{h ? `. ${h}` : ''}"
        aria-disabled={busy}
        tabindex={d.is_default ? 0 : -1}
        data-id={d.id}
        onclick={() => pick(d)}
        onkeydown={(e) => onKey(e, d, pick)}
      >
        <span class="ico"><Icon name={KIND_ICON[d.kind]} size={18} /></span>
        <span class="txt">
          <span class="name">{d.name}</span>
          {#if h}<span class="hint">{h}</span>{/if}
          <span class="lvl" aria-hidden="true"><span style:width="{bar(d.id)}%"></span></span>
        </span>
        <span class="tick" aria-hidden="true">
          {#if d.is_default}<Icon name="check" size={18} />{/if}
        </span>
      </div>
    {/each}
  </div>
{/snippet}

{#snippet volume(which: "input_volume" | "output_volume", label: string, sid: string)}
  {@const v = st?.[which]}
  {#if v}
    {@const isIn = which === "input_volume"}
    <div class="vol">
      <button
        class="icon-btn mute"
        class:muted={v.muted}
        aria-pressed={v.muted}
        aria-label="{v.muted ? 'Unmute' : 'Mute'} {v.device_name}"
        title={v.muted ? "Unmute" : "Mute"}
        onclick={() => toggleMute(which)}
      >
        <Icon
          name={v.muted ? (isIn ? "mic-off" : "speaker-off") : isIn ? "mic" : "speaker"}
          size={18}
        />
      </button>
      <div class="slide">
        <Slider
          id={sid}
          {label}
          value={v.muted ? 0 : v.level}
          display={v.muted ? "Muted" : pct(v.level)}
          onchange={(x) => setLevel(which, x)}
        />
      </div>
    </div>
  {/if}
{/snippet}

<main class="picker" bind:this={card} aria-busy={busy}>
  <section class="live" aria-labelledby="live-h">
    <div class="head">
      <h2 id="live-h">Resona</h2>
      <span class="gate g-{gate}" class:idle={status?.idle} role="status" aria-live="polite">
        <span class="dot" aria-hidden="true"></span>{stateLabel}
      </span>
    </div>
    <Meter
      label="Your mic"
      rmsDb={meters?.in_rms_db ?? -120}
      peakDb={meters?.in_peak_db ?? -120}
      compact
      numbers={false}
    />
    <Meter
      label="What others hear"
      rmsDb={meters?.out_rms_db ?? -120}
      peakDb={meters?.out_peak_db ?? -120}
      compact
      numbers={false}
    />
  </section>
  <hr />
  {#if st}
    <section aria-labelledby="in-h">
      <h2 id="in-h">Microphone</h2>
      {@render deviceList("in-h", st.inputs, pickIn)}
      {@render volume("input_volume", "Mic volume", "pk-in-vol")}
    </section>
    <hr />
    <section aria-labelledby="out-h">
      <h2 id="out-h">Speakers &amp; headphones</h2>
      {@render deviceList("out-h", st.outputs, pickOut)}
      {@render volume("output_volume", "Speaker volume", "pk-out-vol")}
    </section>
  {:else}
    <p class="loading">Finding your devices…</p>
  {/if}
  {#if error}<p class="err" role="alert"><Icon name="alert" size={16} />{error}</p>{/if}
  <footer>
    <button class="btn ghost" onclick={() => bridge?.openSoundSettings()}>
      <Icon name="external" size={16} />Sound settings
    </button>
    <button class="btn" onclick={() => bridge?.openMain()}>
      <Icon name="sparkle" size={16} />Open Resona
    </button>
  </footer>
</main>

<style>
  .picker {
    display: grid;
    gap: 10px;
    padding: 14px 12px 12px;
    background: var(--surface-1);
    min-height: 100%;
    align-content: start;
  }
  h2 {
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
    letter-spacing: 0.02em;
    margin: 0 4px 6px;
  }
  section {
    display: grid;
    gap: 4px;
  }
  .live {
    gap: 8px;
    padding: 0 4px;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .head h2 {
    margin: 0;
  }
  .gate {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    --c: var(--live);
    color: var(--c);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--c);
  }
  .g-ducked {
    --c: var(--duck);
  }
  .g-muted,
  .gate.idle {
    --c: var(--text-3);
  }
  .gate.g-manual_mute {
    --c: var(--manual);
  }
  .g-bypassed {
    --c: var(--warn);
  }
  hr {
    border: 0;
    border-top: 1px solid var(--hairline);
    margin: 2px 0;
    width: 100%;
  }
  .list {
    display: grid;
    gap: 2px;
  }
  .dev {
    display: grid;
    grid-template-columns: 32px 1fr 22px;
    align-items: center;
    gap: 8px;
    min-height: 44px;
    padding: 6px 8px;
    border-radius: var(--radius-ctl);
    cursor: pointer;
    transition: background var(--t-fast) var(--ease);
  }
  .dev:hover {
    background: var(--surface-2);
  }
  .dev.on {
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--hairline-2);
  }
  .dev[aria-disabled="true"] {
    cursor: progress;
  }
  .ico {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 9px;
    background: var(--surface-3);
    color: var(--text-2);
  }
  .on .ico {
    color: var(--live);
  }
  .resona .ico {
    background: linear-gradient(135deg, var(--live), var(--live-2));
    color: #06140f;
  }
  .txt {
    display: grid;
    gap: 3px;
    min-width: 0;
  }
  .name {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hint {
    font-size: 11.5px;
    color: var(--text-3);
    margin-top: -2px;
  }
  .lvl {
    display: block;
    height: 3px;
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .lvl span {
    display: block;
    height: 100%;
    background: linear-gradient(90deg, var(--live), var(--live-2));
    transition: width 66ms linear;
  }
  .tick {
    color: var(--live);
    display: grid;
    place-items: center;
  }
  .vol {
    display: grid;
    grid-template-columns: 36px 1fr;
    align-items: center;
    gap: 6px;
    padding: 6px 4px 0 0;
  }
  .mute.muted {
    color: var(--manual);
  }
  .slide :global(label) {
    font-weight: 400;
    color: var(--text-2);
    font-size: 12px;
  }
  footer {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding-top: 6px;
    border-top: 1px solid var(--hairline);
  }
  footer .btn {
    height: 32px;
    padding: 0 10px;
  }
  .loading {
    color: var(--text-3);
    margin: 8px 4px;
  }
  .err {
    display: flex;
    gap: 6px;
    align-items: center;
    margin: 0 4px;
    color: var(--warn);
    font-size: 12px;
  }
</style>
