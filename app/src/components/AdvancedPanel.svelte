<script lang="ts">
  import { app } from "../lib/app.svelte";
  import { fmtDb, fmtHz, fmtMs, fmtPct } from "../lib/format";
  import type { DenoiserKind } from "../lib/types";
  import Section from "./Section.svelte";
  import Slider from "./Slider.svelte";
  import Toggle from "./Toggle.svelte";

  const p = $derived(app.params);
  const m = $derived(app.meters);
  const lat = $derived(app.latency);
  const st = $derived(app.status);

  const DENOISERS: { id: DenoiserKind; name: string }[] = [
    { id: "dfn3_ll", name: "DeepFilterNet3 · low latency" },
    { id: "dfn3", name: "DeepFilterNet3 · studio (+20 ms)" },
    { id: "rnnoise", name: "RNNoise · battery saver" },
    { id: "off", name: "Off" },
  ];
  const gr = (db: number) => (db > 0.05 ? `−${db.toFixed(1)} dB` : "0 dB");
</script>

<aside class="panel" aria-label="Advanced controls">
  <div class="scroll">
    <Section title="Input">
      <Slider
        id="a-trim"
        label="Input trim"
        min={-24}
        max={24}
        step={0.5}
        value={p.input_trim_db}
        display={fmtDb(p.input_trim_db)}
        onchange={(v) => app.edit((x) => (x.input_trim_db = v))}
      />
      <Toggle
        id="a-hp"
        label="High-pass filter"
        checked={p.hp_enabled}
        onchange={(v) => app.edit((x) => (x.hp_enabled = v))}
      />
      <Slider
        id="a-hp-hz"
        label="High-pass frequency"
        min={40}
        max={200}
        step={5}
        value={p.hp_hz}
        display={fmtHz(p.hp_hz)}
        onchange={(v) => app.edit((x) => (x.hp_hz = v))}
      />
    </Section>

    <Section title="AI noise removal">
      {#snippet aside()}{st?.rebuilding ? "Loading model…" : ""}{/snippet}
      <div class="field">
        <label for="a-den">Model</label>
        <select
          id="a-den"
          value={p.denoiser}
          onchange={(e) => app.edit((x) => (x.denoiser = e.currentTarget.value as DenoiserKind))}
        >
          {#each DENOISERS as d (d.id)}<option value={d.id}>{d.name}</option>{/each}
        </select>
      </div>
      <Slider
        id="a-atten"
        label="Attenuation limit"
        min={10}
        max={60}
        step={1}
        value={p.atten_limit_db}
        display={fmtDb(-p.atten_limit_db, 0)}
        hint="How far noise may be pushed down. Lower sounds more natural."
        onchange={(v) => app.edit((x) => (x.atten_limit_db = v))}
      />
      <Toggle
        id="a-dehiss"
        label="De-hiss while talking"
        hint="Turns the top end down to the mic's hiss floor between the louder parts of words."
        checked={p.dehiss_enabled}
        onchange={(v) => app.edit((x) => (x.dehiss_enabled = v))}
      />
      <Slider
        id="a-dehiss-db"
        label="De-hiss depth"
        min={0}
        max={30}
        step={1}
        value={p.dehiss_db}
        display={fmtDb(-p.dehiss_db, 0)}
        onchange={(v) => app.edit((x) => (x.dehiss_db = v))}
      />
    </Section>

    <Section title="Voice gate">
      {#snippet aside()}<span class="num"
          >VAD {fmtPct(m.vad)} · floor {fmtDb(m.noise_floor_db, 0)}</span
        >{/snippet}
      <Toggle
        id="a-gate"
        label="Auto-mute when you're not talking"
        checked={p.gate.enabled}
        onchange={(v) => app.edit((x) => (x.gate.enabled = v))}
      />
      <Slider
        id="a-margin"
        label="Open above noise floor"
        min={4}
        max={24}
        step={0.5}
        value={p.gate.open_margin_db}
        display={fmtDb(p.gate.open_margin_db)}
        onchange={(v) => app.edit((x) => (x.gate.open_margin_db = v))}
      />
      <Slider
        id="a-vad"
        label="Voice confidence to open"
        min={0.2}
        max={0.9}
        step={0.01}
        value={p.gate.vad_open}
        display={fmtPct(p.gate.vad_open)}
        onchange={(v) =>
          app.edit((x) => {
            x.gate.vad_open = v;
            x.gate.vad_stay = Math.min(x.gate.vad_stay, v);
          })}
      />
      <Slider
        id="a-talker"
        label="Ignore voices quieter than you by"
        min={0}
        max={40}
        step={1}
        value={p.gate.talker_rel_db}
        display={p.gate.talker_rel_db < 12 ? "Off" : `${p.gate.talker_rel_db.toFixed(0)} dB`}
        onchange={(v) => app.edit((x) => (x.gate.talker_rel_db = v < 12 ? 0 : v))}
      />
      <Slider
        id="a-hold"
        label="Hold"
        min={50}
        max={2000}
        step={10}
        value={p.gate.hold_ms}
        display={fmtMs(p.gate.hold_ms, 0)}
        onchange={(v) => app.edit((x) => (x.gate.hold_ms = v))}
      />
      <Slider
        id="a-release"
        label="Release"
        min={20}
        max={1000}
        step={10}
        value={p.gate.release_ms}
        display={fmtMs(p.gate.release_ms, 0)}
        onchange={(v) => app.edit((x) => (x.gate.release_ms = v))}
      />
      <Slider
        id="a-confirm"
        label="Voice needed before opening"
        min={30}
        max={200}
        step={10}
        value={p.gate.confirm_ms}
        display={fmtMs(p.gate.confirm_ms, 0)}
        onchange={(v) => app.edit((x) => (x.gate.confirm_ms = v))}
      />
      <Slider
        id="a-lookahead"
        label="Look-ahead (delay)"
        min={80}
        max={300}
        step={10}
        value={p.gate.lookahead_ms}
        display={fmtMs(p.gate.lookahead_ms, 0)}
        onchange={(v) => app.edit((x) => (x.gate.lookahead_ms = v))}
      />
      <Toggle
        id="a-transients"
        label="Block snaps, claps and clicks"
        checked={p.gate.reject_transients}
        onchange={(v) => app.edit((x) => (x.gate.reject_transients = v))}
      />
      <Toggle
        id="a-expander"
        label="Push down room noise between words"
        checked={p.expander_enabled}
        onchange={(v) => app.edit((x) => (x.expander_enabled = v))}
      />
    </Section>

    <Section title="Tone" open={false}>
      <Toggle
        id="a-mud"
        label="Mud cut ({fmtHz(p.eq.mud_hz)})"
        checked={p.eq.mud_enabled}
        onchange={(v) => app.edit((x) => (x.eq.mud_enabled = v))}
      />
      <Slider
        id="a-mud-db"
        label="Mud cut amount"
        min={-12}
        max={0}
        step={0.5}
        value={p.eq.mud_db}
        display={fmtDb(p.eq.mud_db)}
        onchange={(v) => app.edit((x) => (x.eq.mud_db = v))}
      />
      <Toggle
        id="a-boxy"
        label="Boxiness cut ({fmtHz(p.eq.boxy_hz)})"
        checked={p.eq.boxy_enabled}
        onchange={(v) => app.edit((x) => (x.eq.boxy_enabled = v))}
      />
      <Slider
        id="a-warmth"
        label="Warmth ({fmtHz(p.eq.warmth_hz)})"
        min={0}
        max={8}
        step={0.5}
        value={p.eq.warmth_db}
        display={fmtDb(p.eq.warmth_db)}
        onchange={(v) => app.edit((x) => (x.eq.warmth_db = v))}
      />
      <Slider
        id="a-presence"
        label="Presence ({fmtHz(p.eq.presence_hz)})"
        min={0}
        max={8}
        step={0.5}
        value={p.eq.presence_db}
        display={fmtDb(p.eq.presence_db)}
        onchange={(v) => app.edit((x) => (x.eq.presence_db = v))}
      />
      <Slider
        id="a-air"
        label="Air ({fmtHz(p.eq.air_hz)})"
        min={0}
        max={8}
        step={0.5}
        value={p.eq.air_db}
        display={fmtDb(p.eq.air_db)}
        onchange={(v) => app.edit((x) => (x.eq.air_db = v))}
      />
      <Toggle
        id="a-deess"
        label="De-esser"
        checked={p.deesser_enabled}
        onchange={(v) => app.edit((x) => (x.deesser_enabled = v))}
      />
      <Toggle
        id="a-sat"
        label="Tube warmth"
        checked={p.sat_enabled}
        onchange={(v) => app.edit((x) => (x.sat_enabled = v))}
      />
    </Section>

    <Section title="Dynamics" open={false}>
      {#snippet aside()}<span class="num">comp {gr(m.comp_gr_db)} · lim {gr(m.limiter_gr_db)}</span
        >{/snippet}
      <Toggle
        id="a-comp"
        label="Compressor"
        checked={p.comp.enabled}
        onchange={(v) => app.edit((x) => (x.comp.enabled = v))}
      />
      <Slider
        id="a-thr"
        label="Threshold"
        min={-40}
        max={-6}
        step={0.5}
        value={p.comp.threshold_db}
        display={fmtDb(p.comp.threshold_db)}
        onchange={(v) => app.edit((x) => (x.comp.threshold_db = v))}
      />
      <Slider
        id="a-ratio"
        label="Ratio"
        min={1}
        max={10}
        step={0.1}
        value={p.comp.ratio}
        display={`${p.comp.ratio.toFixed(1)} : 1`}
        onchange={(v) => app.edit((x) => (x.comp.ratio = v))}
      />
      <Toggle
        id="a-lev"
        label="Auto-level"
        hint="Keeps you at the same loudness whether you lean in or back."
        checked={p.leveler_enabled}
        onchange={(v) => app.edit((x) => (x.leveler_enabled = v))}
      />
      <Slider
        id="a-lev-t"
        label="Target"
        min={-30}
        max={-10}
        step={0.5}
        value={p.leveler_target_db}
        display={fmtDb(p.leveler_target_db, 1, "dBFS")}
        onchange={(v) => app.edit((x) => (x.leveler_target_db = v))}
      />
      <Slider
        id="a-lev-r"
        label="Max correction"
        min={0}
        max={12}
        step={0.5}
        value={p.leveler_range_db}
        display={`±${p.leveler_range_db.toFixed(1)} dB`}
        onchange={(v) => app.edit((x) => (x.leveler_range_db = v))}
      />
      <Slider
        id="a-ceil"
        label="Limiter ceiling"
        min={-12}
        max={0}
        step={0.1}
        value={p.limiter_ceiling_db}
        display={fmtDb(p.limiter_ceiling_db, 1, "dBFS")}
        onchange={(v) => app.edit((x) => (x.limiter_ceiling_db = v))}
      />
    </Section>

    <Section title="Latency & performance" open={false}>
      <dl class="num">
        <dt>AI denoiser</dt>
        <dd>{fmtMs(lat?.denoiser_ms ?? 0)}</dd>
        <dt>Inference hand-off</dt>
        <dd>{fmtMs(lat?.pipeline_ms ?? 0)}</dd>
        <dt>Gate look-ahead</dt>
        <dd>{fmtMs(lat?.gate_lookahead_ms ?? 0)}</dd>
        <dt>Limiter</dt>
        <dd>{fmtMs(lat?.limiter_ms ?? 0)}</dd>
        <dt>Device buffers</dt>
        <dd>{fmtMs(st?.io_latency_ms ?? 0)}</dd>
        <dt class="total">Total</dt>
        <dd class="total">{fmtMs((lat?.engine_total_ms ?? 0) + (st?.io_latency_ms ?? 0))}</dd>
        <dt>CPU (one core)</dt>
        <dd>{fmtPct(st?.cpu_load ?? 0, 1)}</dd>
        <dt>Late inference blocks</dt>
        <dd>{st?.late_blocks ?? 0} of {st?.blocks ?? 0}</dd>
        <dt>Inference</dt>
        <dd class="wrap">{st?.ml_decision ?? "—"}</dd>
      </dl>
    </Section>
  </div>
</aside>

<style>
  .panel {
    width: 480px;
    border-left: 1px solid var(--hairline);
    background: var(--surface-1);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .scroll {
    overflow-y: auto;
    padding: 4px 20px 24px;
    user-select: text;
  }
  .field {
    display: grid;
    gap: 6px;
  }
  .field label {
    font-weight: 500;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 6px 12px;
    margin: 0;
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
    text-align: right;
  }
  .total {
    font-weight: 600;
    color: var(--text);
    border-top: 1px solid var(--hairline);
    padding-top: 6px;
  }
  .wrap {
    grid-column: 1 / -1;
    text-align: left;
    color: var(--text-3);
    font-size: 12px;
  }
</style>
