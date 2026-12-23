<script lang="ts">
  import { shortAge, shortDate } from "../lib/format";
  import { STATUS_LABEL } from "../lib/items";
  import type { Status } from "../lib/types";

  let { status, at, now, written }: { status: Status; at: number | null; now: number; written: string } =
    $props();
</script>

<span class="label {status}" title={written}>
  <span class="band">{STATUS_LABEL[status]}</span>
  <span class="written">
    {#if at === null}
      <span>No date</span>
    {:else}
      <span>{shortDate(at, now)}</span>
      <span class="age">{shortAge(at, now)}</span>
    {/if}
  </span>
</span>

<style>
  .label {
    display: block;
    width: var(--label-width);
    border-radius: 3px;
    background: var(--stock);
    color: var(--stock-ink);
    font-size: var(--size-label);
    line-height: 19px;
    overflow: hidden;
    box-shadow: inset 0 0 0 1px var(--stock-edge);
  }

  .band,
  .written {
    display: flex;
    justify-content: space-between;
    padding: 0 7px;
    white-space: nowrap;
  }

  .band {
    font-size: 12px;
    font-stretch: 80%;
    font-weight: 700;
    letter-spacing: 0.01em;
  }

  .probably_done .band {
    background: var(--done);
    color: var(--done-ink);
  }

  .in_use .band {
    background: var(--use);
    color: var(--use-ink);
  }

  .unknown .band {
    background: var(--blank);
    color: var(--blank-ink);
    box-shadow: inset 0 0 0 1px var(--stock-edge);
    border-radius: 3px 3px 0 0;
  }

  .age {
    font-weight: 600;
  }
</style>
