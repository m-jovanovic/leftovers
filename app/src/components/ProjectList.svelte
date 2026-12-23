<script lang="ts">
  import { plural, shortPath } from "../lib/format";
  import type { Group } from "../lib/items";
  import type { Store } from "../lib/store.svelte";
  import Row from "./Row.svelte";

  let { store }: { store: Store } = $props();

  let chosen = $state<string | null>(null);

  // One tab stop for the whole list; arrow keys move it.
  const ids = $derived(store.visible.flatMap((group) => group.items.map((item) => item.id)));
  const current = $derived(chosen !== null && ids.includes(chosen) ? chosen : ids[0]);

  function contents(group: Group): string {
    const worktrees = group.items.filter((item) => item.kind === "worktree").length;
    const processes = group.items.length - worktrees;
    return [
      ...(worktrees > 0 ? [plural(worktrees, "worktree")] : []),
      ...(processes > 0 ? [plural(processes, "process", "processes")] : []),
    ].join(", ");
  }
</script>

{#each store.visible as group (group.path)}
  <section aria-label={group.name}>
    <div class="project">
      <h2>{group.name}</h2>
      <span class="path code">{shortPath(group.path)}</span>
      <span class="contents">{contents(group)}</span>
    </div>
    <ul>
      {#each group.items as item (item.id)}
        <Row {item} {store} current={item.id === current} onfocus={() => (chosen = item.id)} />
      {/each}
    </ul>
  </section>
{/each}

<style>
  section {
    padding-bottom: 22px;
  }

  .project {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 14px var(--gutter) 8px;
    background: var(--shelf);
    border-bottom: 1px solid var(--line);
  }

  h2 {
    font-size: var(--size-project);
    font-weight: 680;
    font-stretch: 92%;
    line-height: 20px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The path gives way before the name does. */
  .path {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-soft);
  }

  .contents {
    flex: none;
    margin-left: auto;
    white-space: nowrap;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }

  @media (max-width: 460px) {
    .path {
      display: none;
    }
  }
</style>
