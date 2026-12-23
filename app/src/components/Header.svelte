<script lang="ts">
  import { timeAgo } from "../lib/format";
  import type { Store } from "../lib/store.svelte";
  import { summarise } from "../lib/summary";
  import Icon from "./Icon.svelte";

  let { store, onsettings }: { store: Store; onsettings: () => void } = $props();

  const summary = $derived(store.groups?.length ? summarise(store.groups) : null);
  const firstRun = $derived(store.settings?.roots.length === 0);
</script>

<header>
  <div class="sentence" aria-live="polite">
    {#if firstRun}
      <h1>Which folder holds your projects?</h1>
      <p>
        Leftovers looks through it for the worktrees, dev servers and open ports that coding agents leave
        behind. {#if summary}What is running right now is already listed below.{/if}
      </p>
      <button class="button strong" onclick={() => store.addFolder()}>Add a folder</button>
    {:else if summary}
      <h1>{summary.lead} <mark class={{ none: store.groups?.every((g) => g.items.every((i) => i.status !== "probably_done")) }}>probably done</mark></h1>
      <p>
        {#each summary.detail as sentence (sentence)}<span class="fact">{sentence} </span>{/each}
      </p>
    {:else if store.groups}
      {#if store.warnings.length === 0}
        <h1>Nothing left behind</h1>
        <p>No linked worktrees and no running dev servers.</p>
      {:else}
        <h1>Nothing found so far</h1>
        <p>Not everything could be read, so there may be more.</p>
      {/if}
    {:else if store.scanError}
      <h1>The scan did not finish</h1>
      <p class="select">{store.scanError}</p>
      <button class="button strong" onclick={() => store.scan()} disabled={store.scanning}>Try again</button>
    {:else}
      <h1>Looking through your projects</h1>
      <p>This takes a few seconds the first time.</p>
    {/if}
  </div>

  <div class="actions">
    <button
      class={["action", { busy: store.scanning }]}
      onclick={() => store.scan()}
      aria-label={store.scanning ? "Scanning" : "Scan again"}
      title="Scan again"
    >
      <Icon name="refresh" />
      <span class="when">
        {#if store.scanning}
          Scanning
        {:else if store.scannedAt !== null}
          Scanned {timeAgo(store.scannedAt, store.now)}
        {:else}
          Scan again
        {/if}
      </span>
    </button>
    <button class="action" onclick={onsettings} aria-label="Settings" title="Settings">
      <Icon name="settings" />
    </button>
  </div>
</header>

<style>
  header {
    display: flex;
    gap: 24px;
    align-items: flex-start;
    justify-content: space-between;
    padding: 22px var(--gutter) 18px;
    background: var(--steel);
  }

  .sentence {
    min-width: 0;
    max-width: 68ch;
  }

  h1 {
    font-size: var(--size-headline);
    font-stretch: 92%;
    font-weight: 650;
    line-height: 32px;
    letter-spacing: -0.012em;
    text-wrap: balance;
  }

  mark {
    display: inline-block;
    padding: 0 0.32em;
    border-radius: 3px;
    background: var(--done);
    color: var(--done-ink);
    font-stretch: 80%;
    font-weight: 700;
    letter-spacing: 0;
  }

  /* Nothing to act on: the label stays blank. */
  .none {
    background: var(--blank);
    color: var(--blank-ink);
  }

  p {
    overflow-wrap: anywhere;
    margin-top: 5px;
    color: var(--ink-soft);
    text-wrap: pretty;
  }

  .fact {
    display: block;
  }

  .strong {
    margin-top: 12px;
  }

  .actions {
    display: flex;
    gap: 4px;
    margin: 0 -8px 0 0;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }

  .action {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 8px;
    border-radius: 3px;
    white-space: nowrap;
  }

  .action:hover {
    color: var(--ink);
    background: var(--shelf);
  }

  .busy :global(svg) {
    animation: turn 900ms linear infinite;
  }

  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }

  @media (max-width: 640px) {
    header {
      gap: 10px;
      padding-top: 16px;
      padding-bottom: 14px;
    }

    h1 {
      line-height: 28px;
    }

    .when {
      display: none;
    }
  }
</style>
