<script lang="ts">
  import { app } from "../lib/app.svelte";
  import Dialog from "./Dialog.svelte";

  let name = $state(app.activePreset ? `${app.activePreset.name} (mine)` : "My preset");
  const valid = $derived(name.trim().length > 0 && name.trim().length <= 40);
  async function save() {
    if (!valid) return;
    await app.savePreset(name.trim());
    app.dialog = null;
  }
</script>

<Dialog title="Save preset" onclose={() => (app.dialog = null)}>
  <label for="preset-name">Name</label>
  <input
    id="preset-name"
    type="text"
    maxlength="40"
    bind:value={name}
    onkeydown={(e) => e.key === "Enter" && save()}
  />
  {#snippet footer()}
    <button class="btn ghost" onclick={() => (app.dialog = null)}>Cancel</button>
    <button class="btn primary" disabled={!valid} onclick={save}>Save</button>
  {/snippet}
</Dialog>
