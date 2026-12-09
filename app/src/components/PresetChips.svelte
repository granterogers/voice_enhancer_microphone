<script lang="ts">
  import { app } from "../lib/app.svelte";

  let group: HTMLDivElement;

  function onkey(e: KeyboardEvent) {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) return;
    e.preventDefault();
    const ids = app.presets.map((p) => p.id);
    const i = ids.indexOf(app.settings.active_preset);
    const n = ids.length;
    const j =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? n - 1
          : (i + (e.key === "ArrowRight" ? 1 : n - 1)) % n;
    void app.applyPreset(ids[j]!).then(() => {
      group.querySelector<HTMLButtonElement>(`[data-id="${ids[j]}"]`)?.focus();
    });
  }
</script>

<div class="wrap">
  <div class="head">
    <span id="presets-label">Preset</span>
    {#if app.modified}
      <button class="link" onclick={() => (app.dialog = "save-preset")}>Save as new…</button>
    {/if}
  </div>
  <div
    class="chips"
    role="radiogroup"
    aria-labelledby="presets-label"
    tabindex="-1"
    bind:this={group}
    onkeydown={onkey}
  >
    {#each app.presets as p (p.id)}
      {@const on = p.id === app.settings.active_preset}
      <button
        role="radio"
        aria-checked={on}
        tabindex={on ? 0 : -1}
        data-id={p.id}
        class:on
        title={p.description}
        onclick={() => app.applyPreset(p.id)}
      >
        {p.name}{#if on && app.modified}<span class="mod" aria-label="(modified)">•</span>{/if}
      </button>
    {/each}
  </div>
</div>

<style>
  .wrap {
    display: grid;
    gap: 8px;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    font-size: 12px;
    color: var(--text-2);
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--live);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  button[role="radio"] {
    height: 30px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid var(--hairline-2);
    background: transparent;
    color: var(--text-2);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition:
      background var(--t-fast) var(--ease),
      color var(--t-fast) var(--ease);
  }
  button[role="radio"]:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  button.on {
    background: var(--text);
    border-color: var(--text);
    color: var(--bg);
  }
  button.on:hover {
    background: var(--text);
    color: var(--bg);
  }
  .mod {
    margin-left: 4px;
  }
</style>
