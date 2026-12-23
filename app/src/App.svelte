<script lang="ts">
  import { tick } from "svelte";
  import { slide } from "svelte/transition";
  import Header from "./components/Header.svelte";
  import NothingFound from "./components/NothingFound.svelte";
  import ProjectList from "./components/ProjectList.svelte";
  import Settings from "./components/Settings.svelte";
  import Toolbar from "./components/Toolbar.svelte";
  import { plural } from "./lib/format";
  import { motion } from "./lib/motion";
  import type { Store } from "./lib/store.svelte";

  let { store }: { store: Store } = $props();

  let input = $state<HTMLInputElement>();
  let list: HTMLElement;
  let settingsOpen = $state(false);
  let warningsOpen = $state(false);

  // A new filter or search starts at the top, not somewhere in the middle.
  $effect(() => {
    void [store.filter, store.query];
    list.scrollTop = 0;
  });

  function closeSettings() {
    settingsOpen = false;
    // It was shown in the panel.
    store.settingsError = null;
  }

  function moveFocus(event: KeyboardEvent): boolean {
    const rows = [...list.querySelectorAll<HTMLElement>("[data-row]")];
    if (rows.length === 0) return false;
    const target = event.target as HTMLElement;
    const at = rows.findIndex((row) => row === target || row.parentElement?.contains(target));
    let next: HTMLElement | undefined;
    if (event.key === "ArrowDown") next = at < 0 ? rows.find((row) => row.tabIndex === 0) : rows[at + 1];
    else if (event.key === "ArrowUp") next = at < 0 ? undefined : rows[at] === target ? rows[at - 1] : rows[at];
    else if (at >= 0 && event.key === "Home") next = rows[0];
    else if (at >= 0 && event.key === "End") next = rows.at(-1);
    if (!next) return at >= 0;
    next.focus();
    // Sticky project headings would otherwise cover the first row.
    if (next === rows[0]) list.scrollTop = 0;
    return true;
  }

  async function onkeydown(event: KeyboardEvent) {
    if (settingsOpen) return;
    const typing = event.target === input;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r") {
      event.preventDefault();
      await store.scan();
    } else if (
      (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey) ||
      ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "f")
    ) {
      event.preventDefault();
      input?.focus();
      input?.select();
    } else if (event.ctrlKey || event.metaKey || event.altKey) {
      return;
    } else if (event.key === "Escape") {
      if (warningsOpen) warningsOpen = false;
      else if (store.query || store.filter !== "all") {
        store.showEverything();
        await tick();
      } else if (typing) input?.blur();
    } else if (["ArrowDown", "ArrowUp"].includes(event.key) || (!typing && ["Home", "End"].includes(event.key))) {
      if (moveFocus(event)) event.preventDefault();
    }
  }
</script>

<svelte:window {onkeydown} />

<div class="window">
  <Header {store} onsettings={() => (settingsOpen = true)} />
  {#if store.groups?.length}
    <Toolbar {store} bind:input />
  {/if}

  <main bind:this={list} aria-busy={store.scanning} tabindex="-1">
    {#if store.settingsError && !settingsOpen}
      <div class="problem" role="alert">
        <p class="select">{store.settingsError}</p>
        <button class="button" onclick={() => (store.settingsError = null)}>Dismiss</button>
      </div>
    {/if}
    <!-- Without a list, the heading says it. -->
    {#if store.scanError && (store.groups || store.settings?.roots.length === 0)}
      <div class="problem" role="alert">
        <p>
          {#if store.groups}<b>The last scan did not finish, so this list may be out of date.</b>{/if}
          <span class="select">{store.scanError}</span>
        </p>
        <button class="button" onclick={() => store.scan()} disabled={store.scanning}>Try again</button>
      </div>
    {/if}

    {#if store.visible.length > 0}
      <ProjectList {store} />
    {:else if store.groups?.length}
      <div class="nothing">
        <p>
          {store.query ? `Nothing here matches “${store.query}”.` : "Nothing here has that status."}
        </p>
        <button class="button" onclick={() => store.showEverything()}>Show everything</button>
      </div>
    {:else if store.groups}
      <NothingFound {store} />
    {:else if !store.scanError}
      <!-- Blank labels, waiting to be written on. -->
      <div class="waiting" aria-hidden="true">
        {#each [46, 62, 38, 54, 30] as width (width)}
          <div><i></i><svg width="{width}%" height="38"><rect width="60%" y="4" height="9" /><rect width="100%" y="24" height="9" /></svg></div>
        {/each}
      </div>
    {/if}
  </main>

  <footer>
    {#if warningsOpen}
      <ul id="warnings" transition:slide={motion()}>
        {#each store.warnings as warning, index (index)}<li class="select">{warning}</li>{/each}
      </ul>
    {/if}
    <div class="line">
      <span>Leftovers only looks. It changes nothing.</span>
      {#if store.warnings.length > 0 && store.groups?.length}
        <button
          aria-expanded={warningsOpen}
          aria-controls="warnings"
          onclick={() => (warningsOpen = !warningsOpen)}
          >{plural(store.warnings.length, "thing")} could not be read</button
        >
      {/if}
    </div>
  </footer>
</div>

{#if settingsOpen}
  <Settings {store} onclose={closeSettings} />
{/if}

<style>
  .window {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  main {
    /* Holds the screen reader texts inside, or they would stretch the page. */
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scroll-padding: 50px 0 12px;
    scrollbar-color: var(--edge) transparent;
    scrollbar-width: thin;
  }

  main:focus-visible {
    outline: none;
  }

  .problem {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    padding: 12px var(--gutter);
    background: var(--alarm-ground);
    color: var(--alarm);
  }

  .problem + .problem {
    border-top: 1px solid var(--shelf);
  }

  .problem p {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .problem .button {
    flex: none;
  }

  .problem b {
    display: block;
    font-weight: 620;
  }

  .problem .button {
    border-color: currentColor;
  }

  .nothing {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
    padding: 28px var(--gutter);
    overflow-wrap: anywhere;
  }

  .waiting {
    padding: 20px var(--gutter);
  }

  .waiting > div {
    display: flex;
    gap: var(--column-gap);
    padding: 7px 0;
    border-top: 1px solid var(--line);
  }

  .waiting i {
    flex: none;
    width: var(--label-width);
    height: 38px;
    border-radius: 3px;
    background: var(--stock);
    box-shadow: inset 0 0 0 1px var(--stock-edge);
  }

  .waiting rect {
    fill: var(--line);
  }

  footer {
    border-top: 1px solid var(--line);
    color: var(--ink-soft);
    font-size: var(--size-small);
  }

  .line {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    padding: 6px var(--gutter);
  }

  .line button {
    text-decoration: underline;
    text-decoration-color: var(--edge);
    text-underline-offset: 3px;
  }

  .line button:hover {
    color: var(--ink);
  }

  #warnings {
    max-height: 160px;
    overflow-y: auto;
    padding: 10px var(--gutter) 4px;
    color: var(--ink);
  }

  #warnings li {
    padding: 2px 0;
    overflow-wrap: anywhere;
  }
</style>
