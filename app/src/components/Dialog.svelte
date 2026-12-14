<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    title,
    onclose,
    children,
    footer,
    wide = false,
  }: {
    title: string;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
    wide?: boolean;
  } = $props();

  let el: HTMLDialogElement;
  const id = `dlg-${Math.random().toString(36).slice(2, 8)}`;

  // Closing because the component is unmounting (another dialog replaced this one) must not
  // report a user close, or it would dismiss the replacement.
  let disposed = false;
  $effect(() => {
    el.showModal();
    return () => {
      disposed = true;
      el.close();
    };
  });
</script>

<dialog
  bind:this={el}
  class:wide
  aria-labelledby={id}
  onclose={() => {
    if (!disposed) onclose();
  }}
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
>
  <div class="head">
    <h2 {id}>{title}</h2>
    <button class="icon-btn" aria-label="Close" onclick={onclose}><Icon name="close" /></button>
  </div>
  <div class="body">{@render children()}</div>
  {#if footer}<div class="foot">{@render footer()}</div>{/if}
</dialog>

<style>
  dialog {
    width: min(400px, calc(100vw - 32px));
    max-height: calc(100vh - 48px);
    padding: 0;
    border: 1px solid var(--hairline-2);
    border-radius: var(--radius-card);
    background: var(--surface-1);
    color: var(--text);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.5);
    display: flex;
    flex-direction: column;
  }
  dialog.wide {
    width: min(560px, calc(100vw - 32px));
  }
  dialog:not([open]) {
    display: none;
  }
  dialog::backdrop {
    background: rgba(5, 6, 9, 0.7);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 10px 4px 20px;
  }
  h2 {
    font-size: 15px;
  }
  .body {
    overflow-y: auto;
    /* Never scroll sideways: one column that may shrink below its content's natural width, so
       long device names, network names and file paths wrap or shorten instead. */
    overflow-x: hidden;
    padding: 8px 20px 16px;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
    overflow-wrap: anywhere;
  }
  .body > :global(*) {
    min-width: 0;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 20px 16px;
    border-top: 1px solid var(--hairline);
  }
</style>
