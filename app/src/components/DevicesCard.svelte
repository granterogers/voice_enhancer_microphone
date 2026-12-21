<script lang="ts">
  // Pick the Windows default microphone and speakers, and set their volume. This used to be a
  // separate tray pop-up; since 1.3.1 it lives in the main window (the tray opens this window).
  import { onMount } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Slider from "./Slider.svelte";
  import { getDevicesBridge, type DevicesBridge } from "../lib/devices-bridge";
  import type { DeviceKind, PickerDevice, PickerLevels, PickerState } from "../lib/types";

  let bridge: DevicesBridge | null = null;
  let st = $state<PickerState | null>(null);
  let levels = $state<PickerLevels>({});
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
    getDevicesBridge().then((b) => {
      if (dead) return;
      bridge = b;
      refresh();
      offs.push(b.onLevels((l) => (levels = l)));
      offs.push(
        b.onShow(() => {
          refresh();
          card?.scrollIntoView({ behavior: "smooth", block: "start" });
          card?.querySelector<HTMLElement>("[role=option][tabindex='0']")?.focus();
        }),
      );
    });
    // Devices come and go (a headset plugged in): re-read them while the window has focus.
    const poll = setInterval(() => {
      if (document.hasFocus() && !busy) refresh();
    }, 2000);
    const onFocus = () => !busy && refresh();
    window.addEventListener("focus", onFocus);
    return () => {
      dead = true;
      clearInterval(poll);
      window.removeEventListener("focus", onFocus);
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

<section
  class="card devices"
  id="devices"
  bind:this={card}
  aria-labelledby="dev-title"
  aria-busy={busy}
>
  <div class="card-head with-icon">
    <Icon name="speaker" size={22} />
    <div>
      <h2 id="dev-title">Microphone and speakers</h2>
      <p>What Windows uses. Pick Resona as the microphone for your calls.</p>
    </div>
  </div>
  {#if st}
    <div class="group">
      <h3 id="in-h">Microphone</h3>
      {@render deviceList("in-h", st.inputs, pickIn)}
      {@render volume("input_volume", "Mic volume", "pk-in-vol")}
    </div>
    <div class="group">
      <h3 id="out-h">Speakers &amp; headphones</h3>
      {@render deviceList("out-h", st.outputs, pickOut)}
      {@render volume("output_volume", "Speaker volume", "pk-out-vol")}
    </div>
  {:else}
    <p class="loading">Finding your devices…</p>
  {/if}
  {#if error}<p class="err" role="alert"><Icon name="alert" size={16} />{error}</p>{/if}
  <button class="link more" onclick={() => bridge?.openSoundSettings()}>
    Open Windows Sound <Icon name="external" size={16} />
  </button>
</section>

<style>
  .card {
    display: grid;
    gap: 12px;
    margin: 0 16px 12px;
    padding: 16px;
    border-radius: var(--radius-card, 14px);
    background: var(--surface-1);
    border: 1px solid var(--hairline);
    scroll-margin-top: 12px;
  }
  .card-head h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .card-head p {
    margin: 2px 0 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .with-icon {
    display: flex;
    gap: 10px;
    align-items: flex-start;
  }
  .with-icon > :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--live);
  }
  .group {
    display: grid;
    gap: 4px;
  }
  h3 {
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
    letter-spacing: 0.02em;
    margin: 0 4px 4px;
  }
  .more {
    border: 0;
    background: none;
    padding: 0;
    color: var(--live);
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    justify-self: start;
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
