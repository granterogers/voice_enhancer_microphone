<script lang="ts">
  let {
    label,
    checked,
    id,
    hint,
    onchange,
  }: {
    label: string;
    checked: boolean;
    id: string;
    hint?: string;
    onchange: (v: boolean) => void;
  } = $props();
</script>

<div class="toggle">
  <div class="text">
    <label for={id} id="{id}-label">{label}</label>
    {#if hint}<p id="{id}-hint">{hint}</p>{/if}
  </div>
  <button
    {id}
    type="button"
    role="switch"
    aria-checked={checked}
    aria-labelledby="{id}-label"
    aria-describedby={hint ? `${id}-hint` : undefined}
    class:on={checked}
    onclick={() => onchange(!checked)}
  >
    <span></span>
  </button>
</div>

<style>
  .toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 36px;
  }
  label {
    font-weight: 500;
    cursor: pointer;
  }
  p {
    margin: 2px 0 0;
    font-size: 12px;
    color: var(--text-3);
  }
  button {
    flex: none;
    position: relative;
    width: 40px;
    height: 24px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid var(--hairline-2);
    background: var(--surface-3);
    cursor: pointer;
    transition: background var(--t-fast) var(--ease);
  }
  button.on {
    background: var(--live);
    border-color: transparent;
  }
  span {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--text);
    transition: transform var(--t-fast) var(--ease);
  }
  .on span {
    transform: translateX(16px);
    background: #06140f;
  }
</style>
