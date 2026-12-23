<script lang="ts">
  import { shortPath } from "../lib/format";
  import type { Store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let { store }: { store: Store } = $props();

  // A folder that could not be read was not checked, so then only the problems are listed.
  const complete = $derived(store.warnings.length === 0);
</script>

<section aria-labelledby="checked">
  <h2 id="checked">{complete ? "What was checked" : "What could not be read"}</h2>
  <ul>
    {#if complete}
      {#each store.settings?.roots ?? [] as root (root)}
        <li><Icon name="check" /><span class="code">{shortPath(root)}</span><span class="result">No linked worktrees</span></li>
      {/each}
      <li><Icon name="check" /><span>Running processes</span><span class="result">No dev servers</span></li>
    {:else}
      {#each store.warnings as warning, index (index)}
        <li class="select">{warning}</li>
      {/each}
    {/if}
  </ul>
</section>

<style>
  section {
    padding: 14px var(--gutter) 22px;
  }

  h2 {
    margin-bottom: 8px;
    font-size: var(--size-project);
    font-stretch: 92%;
    font-weight: 680;
    line-height: 20px;
  }

  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 0;
    border-top: 1px solid var(--line);
    overflow-wrap: anywhere;
  }

  li:last-child {
    border-bottom: 1px solid var(--line);
  }

  .result {
    margin-left: auto;
    color: var(--ink-soft);
    white-space: nowrap;
  }
</style>
