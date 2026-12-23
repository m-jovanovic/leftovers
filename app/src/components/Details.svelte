<script lang="ts">
  import { formatBytes, fullDate, plural, timeAgo } from "../lib/format";
  import { AGENT_LABEL, type Item, type ProcessItem, type WorktreeItem } from "../lib/items";
  import type { Store } from "../lib/store.svelte";
  import CopyButton from "./CopyButton.svelte";

  interface Fact {
    term: string;
    value: string;
    code?: boolean;
    wide?: boolean;
  }

  let { item, store }: { item: Item; store: Store } = $props();

  const when = (at: number | null) =>
    at === null ? "Not known" : `${fullDate(at)} (${timeAgo(at, store.now)})`;

  function files(changed: number | null, untracked: number | null): string {
    if (changed === null || untracked === null) return "Could not be read";
    if (changed + untracked === 0) return "No changes";
    return `${changed} changed, ${untracked} untracked`;
  }

  function commits(unpushed: number | null): string {
    if (unpushed === null) return "No remote, or could not be read";
    return unpushed === 0 ? "All on a remote branch" : `${unpushed} on no remote branch`;
  }

  function aboutWorktree({ worktree: w, path, agent }: WorktreeItem): Fact[] {
    return [
      { term: "Folder", value: w.folderMissing ? `${path} (no longer there)` : path, code: true, wide: true },
      { term: "Branch", value: w.branch ?? "None checked out", code: w.branch !== null, wide: true },
      ...(w.locked ? [{ term: "Locked", value: w.lockReason ?? "Yes, no reason given", wide: true }] : []),
      { term: "Files", value: files(w.changedFiles, w.untrackedFiles) },
      { term: "Latest commit", value: w.head ?? "Could not be read", code: w.head !== null },
      { term: "Commits", value: commits(w.unpushedCommits) },
      { term: "Made by", value: AGENT_LABEL[agent] || "Not known" },
      { term: "Last changed", value: when(w.lastActivityAt), wide: true },
    ];
  }

  function aboutProcess({ process: p, path, agent }: ProcessItem): Fact[] {
    const memory = formatBytes(p.memoryBytes);
    return [
      { term: "Command", value: p.command, code: true, wide: true },
      { term: "Folder", value: p.folderMissing ? `${path} (no longer there)` : path, code: true, wide: true },
      ...p.ports.map((port, index) => ({
        term: index === 0 ? plural(p.ports.length, "Port").replace(/^\d+ /, "") : "",
        value: `${port.port}, ${port.connections === 0 ? "nothing connected" : plural(port.connections, "connection")}, ${
          port.exposed ? "open to other machines on your network" : "this computer only"
        }`,
        wide: true,
      })),
      { term: "Process ID", value: String(p.pid) },
      { term: "Started by", value: p.startedBy ?? "No longer running, or not known" },
      {
        term: "Memory",
        value: p.childCount > 0 ? `${memory} with ${plural(p.childCount, "child process", "child processes")}` : memory,
      },
      { term: "Agent", value: AGENT_LABEL[agent] || "Not known" },
      { term: "Started", value: when(p.startedAt), wide: true },
    ];
  }

  const facts = $derived(item.kind === "worktree" ? aboutWorktree(item) : aboutProcess(item));
</script>

<div class="details">
  <dl>
    {#each facts as fact, index (index)}
      <div class={{ wide: fact.wide }}>
        <dt>{fact.term}</dt>
        <dd class={["select", { code: fact.code }]}>
          {#if fact.term === "Command"}
            {#each fact.value.split(" ") as word, at (at)}<span class="word">{word}</span>{" "}{/each}
          {:else}{fact.value}{/if}
        </dd>
      </div>
    {/each}
  </dl>
  <div class="buttons">
    <CopyButton label="Copy path" done="Path copied" copy={() => store.copy(item.path)} />
    {#if item.kind === "process"}
      <CopyButton
        label="Copy process ID"
        done="Process ID copied"
        copy={() => store.copy(String((item as ProcessItem).process.pid))}
      />
    {/if}
  </div>
</div>

<style>
  .details {
    padding: 6px var(--gutter) 16px calc(var(--gutter) + var(--label-width) + var(--column-gap) + 23px);
  }

  dl {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 5px 16px;
  }

  dl > div {
    display: grid;
    grid-template-columns: 92px minmax(0, 1fr);
    align-items: baseline;
  }

  .wide {
    grid-column: 1 / -1;
  }

  dt {
    color: var(--ink-soft);
  }

  dd {
    overflow-wrap: anywhere;
  }

  /* Break a command between its words, not at the dashes of an option. */
  .word {
    display: inline-block;
    max-width: 100%;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 14px;
  }

  @media (max-width: 640px) {
    .details {
      padding-left: var(--gutter);
    }

    dl {
      grid-template-columns: 1fr;
    }
  }
</style>
