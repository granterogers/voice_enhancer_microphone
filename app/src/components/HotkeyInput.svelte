<script lang="ts">
  import { hotkeyFromEvent } from "../lib/format";

  let {
    id,
    label,
    value,
    onchange,
  }: { id: string; label: string; value: string; onchange: (v: string) => void } = $props();
  let listening = $state(false);

  function onkeydown(e: KeyboardEvent) {
    if (!listening) return;
    if (e.key === "Escape") {
      listening = false;
      return;
    }
    if (e.key === "Tab") return;
    e.preventDefault();
    const k = hotkeyFromEvent(e);
    if (k) {
      onchange(k);
      listening = false;
    }
  }
</script>

<div class="hk">
  <span id="{id}-l">{label}</span>
  <button
    {id}
    class="btn"
    class:listening
    aria-labelledby="{id}-l {id}"
    onclick={() => (listening = !listening)}
    {onkeydown}
    onblur={() => (listening = false)}
  >
    {listening ? "Press keys…" : value.replace(/\+/g, " + ")}
  </button>
</div>

<style>
  .hk {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  span {
    font-weight: 500;
  }
  .btn {
    min-width: 140px;
  }
  .listening {
    border-color: var(--focus);
    color: var(--focus);
  }
</style>
