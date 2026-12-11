<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";

  let {
    label,
    value,
    min = 0,
    max = 1,
    step = 0.01,
    display,
    hint,
    id,
    icon,
    onchange,
  }: {
    label: string;
    value: number;
    min?: number;
    max?: number;
    step?: number;
    display: string;
    hint?: string;
    id: string;
    icon?: IconName;
    onchange: (v: number) => void;
  } = $props();

  const pct = $derived(((value - min) / (max - min)) * 100);
</script>

<div class="slider">
  <div class="row">
    <label for={id}
      >{#if icon}<Icon name={icon} size={18} />{/if}{label}</label
    >
    <output for={id} class="num">{display}</output>
  </div>
  <input
    {id}
    type="range"
    {min}
    {max}
    {step}
    {value}
    style:--pct="{pct}%"
    aria-valuetext={display}
    aria-describedby={hint ? `${id}-hint` : undefined}
    oninput={(e) => onchange(Number(e.currentTarget.value))}
  />
  {#if hint}<p class="hint" id="{id}-hint">{hint}</p>{/if}
</div>

<style>
  .slider {
    display: grid;
    gap: 4px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-weight: 500;
  }
  label :global(svg) {
    color: var(--live);
  }
  output {
    color: var(--text-2);
    font-size: 12px;
  }
  .hint {
    margin: 0;
    font-size: 12px;
    color: var(--text-3);
  }
  input[type="range"] {
    -webkit-appearance: none;
    appearance: none;
    width: 100%;
    height: 20px;
    margin: 0;
    background: transparent;
    cursor: pointer;
  }
  input[type="range"]::-webkit-slider-runnable-track {
    height: 6px;
    border-radius: 999px;
    background: linear-gradient(
      90deg,
      var(--live) 0%,
      var(--live-2) var(--pct),
      var(--surface-3) var(--pct)
    );
  }
  input[type="range"]::-moz-range-track {
    height: 6px;
    border-radius: 999px;
    background: var(--surface-3);
  }
  input[type="range"]::-moz-range-progress {
    height: 6px;
    border-radius: 999px;
    background: linear-gradient(90deg, var(--live), var(--live-2));
  }
  input[type="range"]::-webkit-slider-thumb {
    -webkit-appearance: none;
    width: 18px;
    height: 18px;
    margin-top: -6px;
    border-radius: 50%;
    background: var(--text);
    border: 3px solid var(--bg);
    box-shadow: 0 0 0 1px var(--hairline-2);
    transition: transform var(--t-fast) var(--ease);
  }
  input[type="range"]::-moz-range-thumb {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--text);
    border: 3px solid var(--bg);
  }
  input[type="range"]:hover::-webkit-slider-thumb {
    transform: scale(1.1);
  }
  input[type="range"]:focus-visible {
    outline: none;
  }
  input[type="range"]:focus-visible::-webkit-slider-thumb {
    box-shadow: 0 0 0 3px var(--focus);
  }
</style>
