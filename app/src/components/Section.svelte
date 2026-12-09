<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    title,
    open = true,
    children,
    aside,
  }: { title: string; open?: boolean; children: Snippet; aside?: Snippet } = $props();
</script>

<details {open}>
  <summary>
    <h3>{title}</h3>
    {#if aside}<span class="aside">{@render aside()}</span>{/if}
  </summary>
  <div class="body">{@render children()}</div>
</details>

<style>
  details {
    border-bottom: 1px solid var(--hairline);
  }
  summary {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 44px;
    list-style: none;
    cursor: pointer;
    padding: 0 4px;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::before {
    content: "";
    width: 6px;
    height: 6px;
    border-right: 1.5px solid var(--text-3);
    border-bottom: 1.5px solid var(--text-3);
    transform: rotate(-45deg);
    transition: transform var(--t-fast) var(--ease);
  }
  details[open] summary::before {
    transform: rotate(45deg);
  }
  h3 {
    font-size: 13px;
  }
  .aside {
    margin-left: auto;
    font-size: 12px;
    color: var(--text-3);
  }
  .body {
    display: grid;
    gap: 14px;
    padding: 4px 4px 18px;
  }
</style>
