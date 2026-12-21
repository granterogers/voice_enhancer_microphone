<script lang="ts">
  // Voice check: stay quiet for 3 s, read a short script, then see how good the microphone is
  // and what Resona does to the voice, hear both, apply the suggested fix and check again.
  import { onDestroy } from "svelte";
  import { app } from "../lib/app.svelte";
  import { amountWord } from "../lib/format";
  import type { Finding, VoiceReport } from "../lib/types";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  // Mirrors resona_engine::voicecheck::SCRIPT.
  const SCRIPT = [
    "Hi, it's me. I'm testing my microphone with a few sentences.",
    "She sells sea shells by the sea shore.",
    "Peter picked a peck of pickled peppers.",
    "The quick brown fox jumps over the lazy dog.",
    "Can you hear me clearly? Let's start the meeting.",
    "Thanks, everyone. I'll share my screen in a moment.",
  ];
  const TAKE_S = 30;
  const QUIET_S = 3;
  const MIN_S = 10;

  type Step = "intro" | "recording" | "analysing" | "results" | "error";
  let step = $state<Step>("intro");
  let elapsed = $state(0);
  let report = $state<VoiceReport | null>(null);
  let previous = $state<VoiceReport | null>(null);
  let error = $state("");
  let saved = $state("");
  let saving = $state(false);
  let which = $state<"before" | "after">("after");
  let timer: ReturnType<typeof setInterval> | null = null;
  let heading: HTMLElement | undefined = $state();

  const rec = $derived(app.status?.recording ?? "idle");
  const quiet = $derived(step === "recording" && elapsed < QUIET_S);

  function stopTimer() {
    if (timer) clearInterval(timer);
    timer = null;
  }

  async function start() {
    if (!app.bridge) return;
    if (report) previous = report;
    report = null;
    saved = "";
    error = "";
    elapsed = 0;
    step = "recording";
    const t0 = performance.now();
    stopTimer();
    timer = setInterval(() => (elapsed = (performance.now() - t0) / 1000), 100);
    void app.bridge.voiceCheckStart().catch((e) => fail(e));
  }

  async function finish() {
    await app.bridge?.voiceCheckFinish();
  }

  function fail(e: unknown) {
    stopTimer();
    error = String(e).replace(/^Error: /, "");
    step = "error";
  }

  // The take ends at 30 s (host) or on Done; then measure it.
  $effect(() => {
    if (step === "recording" && elapsed > 0.5 && rec === "ready") void analyse();
  });

  async function analyse() {
    stopTimer();
    step = "analysing";
    try {
      report = await app.bridge!.voiceCheckReport();
      step = "results";
      queueMicrotask(() => heading?.focus());
    } catch (e) {
      fail(e);
    }
  }

  async function applyAndAgain() {
    const s = report?.suggest;
    if (!s) return;
    app.setSimple({ ...app.simple, noise_removal: s.noise_removal, richness: s.richness });
    await start();
  }

  async function save() {
    saving = true;
    try {
      saved = await app.bridge!.voiceCheckSave();
    } catch (e) {
      error = String(e).replace(/^Error: /, "");
    } finally {
      saving = false;
    }
  }

  const ICON = { good: "check", warn: "info", bad: "alert" } as const;
  const LEVEL = { good: "Good", warn: "Could be better", bad: "Problem" } as const;
  const mic = $derived(report?.findings.filter((f) => f.area === "mic") ?? []);
  const resona = $derived(report?.findings.filter((f) => f.area === "resona") ?? []);
  const scoreWord = (s: number) =>
    s >= 90 ? "Great" : s >= 70 ? "Good" : s >= 50 ? "Fair" : "Poor";
  const delta = (now: number, was: number | undefined) =>
    was === undefined || was === now ? "" : now > was ? ` (up from ${was})` : ` (down from ${was})`;
  const warmthWord = (v: number) =>
    v < 0.2 ? "Natural" : v < 0.45 ? "Light" : v < 0.8 ? "Warm" : "Rich";

  // The take lives in memory only while this panel is open, unless saved (docs/PRIVACY.md).
  onDestroy(() => {
    stopTimer();
    void app.bridge?.discardRecording();
  });
</script>

{#snippet findings(list: Finding[])}
  <ul class="findings">
    {#each list as f (f.title)}
      <li class="f-{f.level}">
        <span class="ico"><Icon name={ICON[f.level]} size={18} label={LEVEL[f.level]} /></span>
        <div>
          <strong>{f.title}</strong>
          <p>{f.detail}</p>
        </div>
      </li>
    {/each}
  </ul>
{/snippet}

<Dialog title="Voice check" onclose={() => (app.dialog = null)}>
  {#if step === "intro"}
    <p>
      Find out how your microphone really sounds and what Resona does to your voice. Put on
      headphones if you have them, sit as you would on a call, then:
    </p>
    <ol class="steps">
      <li>Stay quiet for 3 seconds, so Resona hears the room.</li>
      <li>Read a few sentences out loud at your normal volume (about 20 seconds).</li>
      <li>See the results, hear your raw mic and Resona side by side, and fix what it finds.</li>
    </ol>
    <p class="small">
      The recording stays in memory and is deleted when you close this, unless you choose to save
      it.
    </p>
    <button class="btn primary big" onclick={start}><Icon name="record" size={18} /> Start</button>
  {:else if step === "recording"}
    <div class="rec" role="status" aria-live="polite">
      <span class="dot" aria-hidden="true"></span>
      {#if quiet}
        <strong>Stay quiet… {Math.ceil(QUIET_S - elapsed)}</strong>
      {:else}
        <strong>Now read this out loud</strong>
      {/if}
    </div>
    <div class="bar" aria-hidden="true">
      <span style:width="{Math.min(100, (elapsed / TAKE_S) * 100)}%"></span>
    </div>
    <ol class="script" class:dim={quiet} aria-label="Sentences to read">
      {#each SCRIPT as line (line)}<li>{line}</li>{/each}
    </ol>
    <div class="row">
      <button class="btn primary" disabled={elapsed < MIN_S} onclick={finish}>
        <Icon name="check" size={18} /> I'm done
      </button>
      <span class="small">{Math.max(0, Math.ceil(TAKE_S - elapsed))} s left</span>
    </div>
  {:else if step === "analysing"}
    <p role="status" aria-live="polite" class="analysing">Listening back to your take…</p>
  {:else if step === "error"}
    <p class="err" role="alert"><Icon name="alert" size={18} /> {error}</p>
    <button class="btn" onclick={start}>Try again</button>
  {:else if report}
    <h3 class="visually-hidden" tabindex="-1" bind:this={heading}>Results</h3>
    <div class="scores">
      <div class="score">
        <span class="num">{report.mic_score}</span>
        <span class="lbl">Your microphone</span>
        <span class="word"
          >{scoreWord(report.mic_score)}{delta(report.mic_score, previous?.mic_score)}</span
        >
      </div>
      <div class="score">
        <span class="num">{report.resona_score}</span>
        <span class="lbl">What Resona does</span>
        <span class="word"
          >{scoreWord(report.resona_score)}{delta(
            report.resona_score,
            previous?.resona_score,
          )}</span
        >
      </div>
    </div>

    <section aria-labelledby="vc-listen">
      <h3 id="vc-listen">Hear the difference</h3>
      <div class="segs" role="radiogroup" aria-labelledby="vc-listen">
        <button
          role="radio"
          class="seg"
          aria-checked={which === "before"}
          onclick={() => (which = "before")}>Raw mic</button
        >
        <button
          role="radio"
          class="seg"
          aria-checked={which === "after"}
          onclick={() => (which = "after")}>With Resona</button
        >
      </div>
      {#if rec === "playing"}
        <button class="btn" onclick={() => app.bridge?.stopPlayback()}
          ><Icon name="stop" size={18} /> Stop</button
        >
      {:else}
        <button class="btn" onclick={() => app.bridge?.playback(which)}
          ><Icon name="play" size={18} /> Play {which === "before"
            ? "raw mic"
            : "with Resona"}</button
        >
      {/if}
    </section>

    <section aria-labelledby="vc-mic">
      <h3 id="vc-mic">Your microphone</h3>
      {@render findings(mic)}
    </section>
    <section aria-labelledby="vc-resona">
      <h3 id="vc-resona">What Resona does to your voice</h3>
      {@render findings(resona)}
    </section>

    {#if report.suggest}
      {@const s = report.suggest}
      <section class="suggest" aria-labelledby="vc-fix">
        <h3 id="vc-fix"><Icon name="sparkle" size={18} /> Suggested change</h3>
        <ul>
          {#if Math.abs(s.noise_removal - app.simple.noise_removal) > 0.01}
            <li>
              Background noise removal: {amountWord(app.simple.noise_removal)} → {amountWord(
                s.noise_removal,
              )}
            </li>
          {/if}
          {#if Math.abs(s.richness - app.simple.richness) > 0.01}
            <li>
              Voice warmth: {warmthWord(app.simple.richness)} → {warmthWord(s.richness)}
            </li>
          {/if}
        </ul>
        <button class="btn primary" onclick={applyAndAgain}>
          <Icon name="sparkle" size={18} /> Apply and check again
        </button>
      </section>
    {/if}

    <div class="row wrap">
      <button class="btn" onclick={start}><Icon name="record" size={18} /> Check again</button>
      <button class="btn ghost" disabled={saving || !!saved} onclick={save}>
        <Icon name="download" size={18} />
        {saved ? "Saved" : "Save the recordings"}
      </button>
    </div>
    {#if saved}
      <p class="small saved" role="status">
        Saved "1 - raw mic.wav", "2 - with Resona.wav" and the report in <strong>{saved}</strong>.
        <button class="link" onclick={() => app.bridge?.openVoiceCheckFolder(saved)}>
          Open folder <Icon name="external" size={14} />
        </button>
      </p>
    {/if}
    {#if error}<p class="err" role="alert"><Icon name="alert" size={16} /> {error}</p>{/if}
  {/if}
</Dialog>

<style>
  p {
    margin: 0 0 10px;
  }
  .small {
    font-size: 12px;
    color: var(--text-2);
  }
  .steps {
    margin: 0 0 12px;
    padding-left: 20px;
    display: grid;
    gap: 6px;
  }
  .big {
    width: 100%;
    justify-content: center;
  }
  .rec {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 16px;
    margin-bottom: 8px;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--manual);
  }
  .bar {
    height: 4px;
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
    margin-bottom: 12px;
  }
  .bar span {
    display: block;
    height: 100%;
    background: linear-gradient(90deg, var(--live), var(--live-2));
    transition: width 100ms linear;
  }
  .script {
    margin: 0 0 14px;
    padding: 12px 12px 12px 32px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
    display: grid;
    gap: 8px;
    font-size: 16px;
    line-height: 1.4;
    color: var(--text);
    transition: opacity var(--t-fast) var(--ease);
  }
  .script.dim {
    opacity: 0.4;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .row.wrap {
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .analysing {
    color: var(--text-2);
  }
  .scores {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-bottom: 14px;
  }
  .score {
    display: grid;
    justify-items: start;
    gap: 2px;
    padding: 12px;
    border-radius: var(--radius-ctl);
    background: var(--surface-2);
  }
  .num {
    font-size: 28px;
    font-weight: 600;
    line-height: 1;
  }
  .lbl {
    font-size: 12px;
    color: var(--text-2);
  }
  .word {
    font-size: 13px;
    font-weight: 500;
  }
  section {
    margin-bottom: 14px;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-2);
  }
  .segs {
    display: flex;
    gap: 6px;
    margin-bottom: 8px;
  }
  .seg {
    flex: 1;
    height: 32px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    font: inherit;
  }
  .seg[aria-checked="true"] {
    background: var(--text);
    color: var(--bg);
  }
  .findings {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  .findings li {
    display: grid;
    grid-template-columns: 22px 1fr;
    gap: 8px;
    align-items: start;
  }
  .findings p {
    margin: 2px 0 0;
    font-size: 12.5px;
    color: var(--text-2);
  }
  .ico {
    display: grid;
    place-items: center;
    padding-top: 1px;
  }
  .f-good .ico {
    color: var(--live);
  }
  .f-warn .ico {
    color: var(--warn);
  }
  .f-bad .ico {
    color: var(--manual);
  }
  .suggest {
    padding: 12px;
    border-radius: var(--radius-ctl);
    border: 1px solid var(--hairline-2);
  }
  .suggest h3 {
    color: var(--text);
  }
  .suggest ul {
    margin: 0 0 10px;
    padding-left: 18px;
    font-size: 13px;
  }
  .saved {
    overflow-wrap: anywhere;
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--live);
    font: inherit;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .err {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--warn);
  }
</style>
