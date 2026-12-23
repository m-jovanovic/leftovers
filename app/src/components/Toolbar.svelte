<script lang="ts">
  import { plural } from "../lib/format";
  import { STATUS_LABEL, type Filter } from "../lib/items";
  import type { Store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let { store, input = $bindable() }: { store: Store; input: HTMLInputElement | undefined } = $props();

  const filters: { value: Filter; label: string }[] = [
    { value: "all", label: "All" },
    { value: "probably_done", label: STATUS_LABEL.probably_done },
    { value: "unknown", label: STATUS_LABEL.unknown },
    { value: "in_use", label: STATUS_LABEL.in_use },
  ];
</script>

<div class="toolbar">
  <div class="filters" role="group" aria-label="Show">
    {#each filters as { value, label } (value)}
      <button
        class={value}
        aria-pressed={store.filter === value}
        onclick={() => (store.filter = store.filter === value ? "all" : value)}
      >
        {#if value !== "all"}<i></i>{/if}<span class="word" data-word={label}>{label}</span>
        <span class="count">{store.counts[value]}</span>
      </button>
    {/each}
  </div>

  <span class="sr" role="status">{store.query ? `${plural(store.counts[store.filter], "item")} found` : ""}</span>
  <label class="search">
    <span class="sr">Search</span>
    <Icon name="search" />
    <input
      bind:this={input}
      bind:value={store.query}
      type="text"
      placeholder="Search"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      aria-keyshortcuts="/"
    />
    {#if store.query}
      <button
        aria-label="Clear search"
        onclick={() => {
          store.query = "";
          input?.focus();
        }}><Icon name="close" /></button
      >
    {:else}
      <kbd aria-hidden="true">/</kbd>
    {/if}
  </label>
</div>

<style>
  .toolbar {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 16px;
    padding: 0 var(--gutter);
    background: var(--steel);
    border-bottom: 1px solid var(--line);
  }

  .filters {
    display: flex;
    gap: 22px;
  }

  .filters button {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 36px;
    color: var(--ink-soft);
    white-space: nowrap;
  }

  .filters button:hover,
  .filters button[aria-pressed="true"] {
    color: var(--ink);
  }

  .filters button[aria-pressed="true"] {
    font-weight: 650;
    box-shadow: inset 0 -3px 0 var(--ink);
  }

  /* Room for the bold cut, so choosing a filter does not push the others along. */
  .word {
    display: grid;
  }

  .word::after {
    content: attr(data-word);
    height: 0;
    overflow: hidden;
    visibility: hidden;
    font-weight: 650;
  }

  .count {
    font-weight: 400;
    color: var(--ink-soft);
  }

  i {
    width: 10px;
    height: 10px;
    border-radius: 2px;
    background: var(--blank);
    box-shadow: inset 0 0 0 1px var(--edge);
  }

  .probably_done i {
    background: var(--done);
    box-shadow: none;
  }

  .in_use i {
    background: var(--use-mark);
    box-shadow: none;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 220px;
    height: 28px;
    margin-bottom: 8px;
    padding: 0 7px;
    border: 1px solid var(--edge);
    border-radius: 3px;
    background: var(--field);
    color: var(--ink-soft);
  }

  .search:focus-within {
    border-color: var(--ink);
    box-shadow: 0 0 0 1px var(--ink);
  }

  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    padding: 0;
    background: none;
    color: var(--ink);
    outline: none;
  }

  .search input::placeholder {
    color: var(--ink-soft);
    opacity: 1;
  }

  kbd {
    padding: 0 5px;
    border: 1px solid var(--line);
    border-radius: 2px;
    font: 11px/16px var(--code);
  }

  @media (max-width: 760px) {
    .toolbar {
      flex-direction: column-reverse;
      align-items: stretch;
      gap: 0;
    }

    .search {
      width: auto;
      margin: 0;
    }

    .filters {
      justify-content: space-between;
      gap: 8px;
    }
  }

  @media (max-width: 460px) {
    .filters button {
      gap: 5px;
      font-size: var(--size-small);
    }
  }
</style>
