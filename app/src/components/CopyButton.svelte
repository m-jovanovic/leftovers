<script lang="ts">
  import Icon from "./Icon.svelte";

  let { label, done, copy }: { label: string; done: string; copy: () => Promise<boolean> } = $props();

  let result = $state<"copied" | "failed" | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => () => clearTimeout(timer));

  async function onclick() {
    result = (await copy()) ? "copied" : "failed";
    clearTimeout(timer);
    timer = setTimeout(() => (result = null), 2000);
  }
</script>

<button class={["button", { copied: result === "copied" }]} {onclick}>
  <!-- Both wordings share one cell, so the button never changes width. -->
  <span class={["face", { hidden: result !== null }]}>{label}</span>
  <span class={["face", { hidden: result !== "copied" }]} aria-hidden="true"><Icon name="check" />{done}</span>
  <span class={["face", { hidden: result !== "failed" }]} aria-hidden="true">Could not copy</span>
</button>
<span class="sr" role="status">{result === "copied" ? done : result === "failed" ? "Could not copy" : ""}</span>

<style>
  .button {
    display: inline-grid;
  }

  .face {
    grid-area: 1 / 1;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
  }

  .hidden {
    opacity: 0;
  }

  .copied,
  .copied:hover {
    background: var(--ink);
    border-color: var(--ink);
    color: var(--shelf);
  }
</style>
