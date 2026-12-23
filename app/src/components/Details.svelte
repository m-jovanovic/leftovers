<script lang="ts">
  import { formatBytes, fullDate, plural, timeAgo } from "../lib/format";
  import { AGENT_LABEL, type Item, type ProcessItem, type WorktreeItem } from "../lib/items";
  import type { Store } from "../lib/store.svelte";
  import type { Port, Worktree } from "../lib/types";
  import CopyButton from "./CopyButton.svelte";

  interface Fact {
    term: string;
    /** More than one is set on lines of its own. */
    value: string | string[];
    /** Said after the value, and left out when it is selected. */
    note?: string;
    code?: boolean;
    wide?: boolean;
  }

  let { item, store }: { item: Item; store: Store } = $props();

  const when = (at: number | null) =>
    at === null ? "Not known" : `${fullDate(at)} (${timeAgo(at, store.listedAt)})`;

  const GONE = "no longer there";

  function files({ folderMissing, changedFiles: changed, untrackedFiles: untracked }: Worktree): string {
    if (folderMissing) return "Gone with the folder";
    if (changed === null && untracked === null) return "Could not be read";
    if (changed === 0 && untracked === 0) return "No changes";
    return `${changed ?? "Unknown number"} changed, ${untracked ?? "unknown number"} untracked`;
  }

  function commits({ folderMissing, unpushedCommits: unpushed }: Worktree): string {
    if (unpushed === null) return folderMissing ? "Not checked" : "No remote, or could not be read";
    return unpushed === 0 ? "All on a remote branch" : `${unpushed} on no remote branch`;
  }

  // Not a number: on macOS and Windows the scanner only learns that there are some.
  function aboutPort({ port, connections, exposed }: Port): string {
    return `${port}, ${connections > 0 ? "something is connected" : "no connections seen"}, ${
      exposed ? "open to other machines on your network" : "this computer only"
    }`;
  }

  function aboutWorktree({ worktree: w, path, agent }: WorktreeItem): Fact[] {
    return [
      { term: "Folder", value: path, note: w.folderMissing ? GONE : undefined, code: true, wide: true },
      { term: "Branch", value: w.branch ?? "None checked out", code: w.branch !== null, wide: true },
      ...(w.locked ? [{ term: "Locked", value: w.lockReason ?? "Yes, no reason given", wide: true }] : []),
      { term: "Files", value: files(w) },
      { term: "Latest commit", value: w.head ?? "Could not be read", code: w.head !== null },
      { term: "Commits", value: commits(w) },
      { term: "Made by", value: AGENT_LABEL[agent] || "Not known" },
      { term: "Last changed", value: when(w.lastActivityAt), wide: true },
    ];
  }

  function aboutProcess({ process: p, path, agent }: ProcessItem): Fact[] {
    const memory = formatBytes(p.memoryBytes);
    return [
      { term: "Command", value: p.command, code: true, wide: true },
      { term: "Folder", value: path, note: p.folderMissing ? GONE : undefined, code: true, wide: true },
      ...(p.ports.length > 0
        ? [{ term: p.ports.length === 1 ? "Port" : "Ports", value: p.ports.map(aboutPort), wide: true }]
        : []),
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
        {#each [fact.value].flat() as value, line (line)}
          <dd>
            <span class={["select", { code: fact.code }]}
              >{#if fact.term === "Command"}{#each value.split(" ") as word, at (at)}{at > 0 ? " " : ""}<span
                    class="word">{word}</span
                  >{/each}{:else if fact.term === "Folder"}{#each value.match(/[^/\\]+[/\\]*|[/\\]+/g) ?? [value] as part, at (at)}{part}<wbr
                  />{/each}{:else}{value}{/if}</span
            >
            {#if fact.note}<span class="note">{fact.note}</span>{/if}
          </dd>
        {/each}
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
    grid-column: 2;
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--ink-soft);
    white-space: nowrap;
  }

  .note::before {
    content: "(";
  }

  .note::after {
    content: ")";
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
