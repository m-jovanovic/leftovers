<script lang="ts">
  import { slide } from "svelte/transition";
  import { fullDate, longAge } from "../lib/format";
  import { AGENT_LABEL, STATUS_LABEL, type Item } from "../lib/items";
  import { motion } from "../lib/motion";
  import type { Store } from "../lib/store.svelte";
  import Details from "./Details.svelte";
  import Icon from "./Icon.svelte";
  import StatusLabel from "./StatusLabel.svelte";

  let {
    item,
    store,
    current,
    onfocus,
  }: { item: Item; store: Store; current: boolean; onfocus: () => void } = $props();

  const uid = $props.id();
  const open = $derived(store.open.has(item.id));
  const exposed = $derived(item.ports.some((port) => port.exposed));

  const spoken = $derived(
    [
      STATUS_LABEL[item.status],
      `${item.kind} ${item.name}`,
      item.kind === "process" && item.inside ? `in ${item.inside}` : "",
      item.reason,
      item.ports.length > 0 ? `port ${item.ports.map((port) => port.port).join(", ")}` : "",
      exposed ? "open to your network" : "",
      AGENT_LABEL[item.agent],
      item.at === null
        ? ""
        : item.kind === "worktree"
          ? `last changed ${longAge(item.at, store.listedAt)} ago`
          : `started ${longAge(item.at, store.listedAt)} ago`,
    ]
      .filter(Boolean)
      .join(", "),
  );

  const written = $derived(
    item.at === null
      ? "The date could not be read"
      : `${item.kind === "worktree" ? "Last changed" : "Started"} ${fullDate(item.at)}`,
  );

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || !open) return;
    event.stopPropagation();
    store.toggle(item.id);
    (event.currentTarget as HTMLElement).querySelector<HTMLElement>("[data-row]")?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<li class={{ open }} {onkeydown}>
  <button
    class="row"
    data-row
    tabindex={current ? 0 : -1}
    aria-expanded={open}
    aria-controls={open ? uid : undefined}
    aria-label={spoken}
    onclick={(event) => {
      // WebKit on macOS does not focus a clicked button, and the arrow keys start from the focus.
      event.currentTarget.focus();
      store.toggle(item.id);
    }}
    {onfocus}
  >
    <StatusLabel status={item.status} at={item.at} now={store.listedAt} {written} />
    <span class="main">
      <span class="name">
        <Icon name={item.kind} />
        <b>{item.name}</b>
        {#if item.kind === "process" && item.inside}
          <span class="inside">in {item.inside}</span>
        {:else if item.kind === "worktree" && item.worktree.branch === null}
          <span class="inside">no branch</span>
        {/if}
      </span>
      <span class="reason">{item.reason}</span>
    </span>
    <span class={["port", { none: item.ports.length === 0 }]}>
      {#if item.ports[0]}
        <span class="code"
          >:{item.ports[0].port}{#if item.ports.length > 1}<span class="more">+{item.ports.length - 1}</span
            >{/if}</span
        >
        {#if exposed}<span class="exposed">on your network</span>{/if}
      {/if}
    </span>
    <span class={["agent", { none: item.agent === "unknown" }]}>{AGENT_LABEL[item.agent]}</span>
    <span class="chevron"><Icon name="chevron" /></span>
  </button>
  {#if open}
    <div id={uid} transition:slide={motion()}>
      <Details {item} {store} />
    </div>
  {/if}
</li>

<style>
  li {
    border-bottom: 1px solid var(--line);
  }

  .row {
    display: grid;
    grid-template-columns: var(--label-width) minmax(0, 1fr) 96px 82px 16px;
    column-gap: var(--column-gap);
    align-items: start;
    width: 100%;
    padding: 7px var(--gutter);
  }

  .row:hover,
  .open {
    background: var(--press);
  }

  .row:focus-visible {
    outline-offset: -2px;
  }

  .main {
    min-width: 0;
  }

  .name {
    display: flex;
    align-items: center;
    gap: 7px;
    line-height: 20px;
  }

  .name :global(svg) {
    color: var(--ink-soft);
  }

  b {
    font-weight: 620;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .inside {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-soft);
  }

  .reason {
    display: block;
    padding-left: 23px;
    text-wrap: pretty;
  }

  .port,
  .agent {
    line-height: 20px;
  }

  .port .code {
    display: block;
    font-weight: 500;
  }

  .more,
  .agent {
    color: var(--ink-soft);
  }

  .exposed {
    display: block;
    font-size: var(--size-small);
    line-height: 18px;
  }

  .more {
    margin-left: 7px;
  }

  .chevron {
    padding-top: 2px;
    color: var(--ink-soft);
  }

  .chevron :global(svg) {
    transition: transform var(--quick);
  }

  .open .chevron :global(svg) {
    transform: rotate(90deg);
  }

  @media (max-width: 640px) {
    .row {
      display: flex;
      flex-wrap: wrap;
      column-gap: 0;
    }

    .row > :global(.label) {
      flex: none;
    }

    .main {
      flex: 1;
      width: calc(100% - var(--label-width) - 16px);
      padding: 0 8px 0 var(--column-gap);
    }

    .chevron {
      order: 1;
    }

    /* Port and agent share a third line under the reason. */
    .row::after {
      content: "";
      order: 2;
      flex-basis: 100%;
    }

    .port,
    .agent {
      order: 3;
      display: flex;
      gap: 6px;
      margin-right: 12px;
      font-size: var(--size-small);
      line-height: 18px;
    }

    .port:not(.none),
    .port.none + .agent {
      margin-left: calc(var(--label-width) + var(--column-gap) + 23px);
    }

    .none {
      display: none;
    }
  }
</style>
