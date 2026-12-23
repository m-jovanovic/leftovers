<script lang="ts">
  import { formatHours } from "../lib/format";
  import type { Store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let { store, onclose }: { store: Store; onclose: () => void } = $props();

  let dialog: HTMLDialogElement;
  let add = $state<HTMLButtonElement>();
  $effect(() => dialog.showModal());

  const settings = $derived(store.settings);

  /** The usual choices, plus whatever is stored if it is not one of them. */
  const choices = (usual: number[], stored: number) =>
    [...new Set([...usual, stored])].sort((a, b) => a - b);
</script>

{#snippet limit(name: "worktreeIdleHours" | "processAgeHours", legend: string, usual: number[])}
  {#if settings}
    <fieldset>
      <legend>{legend}</legend>
      <div class="choices">
        {#each choices(usual, settings[name]) as hours (hours)}
          <label>
            <input
              type="radio"
              {name}
              value={hours}
              checked={settings[name] === hours}
              onchange={() => store.save({ [name]: hours })}
            />
            <span>{formatHours(hours)}</span>
          </label>
        {/each}
      </div>
    </fieldset>
  {/if}
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  aria-labelledby="settings-title"
  {onclose}
  onclick={(event) => event.target === dialog && dialog.close()}
>
  <div class="sheet">
    <div class="top">
      <h2 id="settings-title">Settings</h2>
      <button class="close" aria-label="Close settings" onclick={() => dialog.close()}>
        <Icon name="close" />
      </button>
    </div>

    {#if store.settingsError}
      <p class="error select" role="alert">{store.settingsError}</p>
    {/if}

    {#if !settings}
      <button class="button retry" onclick={() => store.loadSettings()}>Try again</button>
    {:else}
      <section aria-labelledby="folders-title">
        <h3 id="folders-title">Folders to look in</h3>
        {#if settings.roots.length > 0}
          <ul>
            {#each settings.roots as root (root)}
              <li>
                <span class="code select">{root}</span>
                <button
                  class="quiet"
                  aria-label="Stop looking in {root}"
                  onclick={() => {
                    // The button goes away with its row, so the focus moves on first.
                    add?.focus();
                    void store.save({ roots: settings.roots.filter((r) => r !== root) });
                  }}
                  >Stop looking here</button
                >
              </li>
            {/each}
          </ul>
        {:else}
          <p class="hint">None yet, so only running processes are listed.</p>
        {/if}
        <button bind:this={add} class="button" onclick={() => store.addFolder()}>Add a folder</button>
      </section>

      <section>
        <h3>When something is probably done</h3>
        {@render limit("worktreeIdleHours", "A clean, pushed worktree nobody has touched for", [24, 72, 168, 336, 720])}
        {@render limit("processAgeHours", "An abandoned process that has been running for", [6, 24, 72, 168])}
      </section>

      <p class="hint">
        Changes are saved as you make them. They only affect what is listed: the folders and everything in
        them stay as they are.
      </p>
    {/if}
  </div>
</dialog>

<style>
  dialog {
    width: min(420px, 100vw);
    height: 100vh;
    max-width: none;
    max-height: none;
    margin: 0 0 0 auto;
    padding: 0;
    border: 0;
    border-left: 1px solid var(--edge);
    background: var(--shelf);
    color: var(--ink);
  }

  dialog[open] {
    animation: arrive 180ms cubic-bezier(0.2, 0.8, 0.3, 1);
  }

  dialog::backdrop {
    background: rgb(11 21 27 / 45%);
    animation: dim 180ms;
  }

  @keyframes arrive {
    from {
      transform: translateX(32px);
      opacity: 0;
    }
  }

  @keyframes dim {
    from {
      background: rgb(11 21 27 / 0%);
    }
  }

  .sheet {
    display: flex;
    flex-direction: column;
    gap: 28px;
    min-height: 100%;
    padding: 18px var(--gutter) 24px;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  h2 {
    font-size: 19px;
    font-stretch: 92%;
    font-weight: 650;
    line-height: 28px;
  }

  h3 {
    margin: 0 0 8px;
    font-size: var(--size-project);
    font-stretch: 92%;
    font-weight: 680;
    line-height: 20px;
  }

  .close {
    margin-right: -6px;
    padding: 6px;
    border-radius: 3px;
  }

  .close:hover {
    background: var(--press);
  }

  ul {
    margin-bottom: 12px;
    border-bottom: 1px solid var(--line);
  }

  li {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 16px;
    padding: 8px 0;
    border-top: 1px solid var(--line);
  }

  .quiet {
    flex: none;
    color: var(--ink-soft);
    text-decoration: underline;
    text-decoration-color: var(--edge);
    text-underline-offset: 3px;
  }

  .quiet:hover {
    color: var(--ink);
  }

  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }

  fieldset + fieldset {
    margin-top: 16px;
  }

  legend {
    padding: 0;
    margin-bottom: 7px;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .choices label {
    position: relative;
  }

  .choices input {
    position: absolute;
    inset: 0;
    opacity: 0;
  }

  .choices span {
    display: block;
    padding: 4px 10px;
    border: 1px solid var(--edge);
    border-radius: 3px;
  }

  .choices label:hover span {
    background: var(--press);
  }

  .choices input:checked + span {
    border-color: var(--ink);
    background: var(--ink);
    color: var(--shelf);
    font-weight: 550;
  }

  .choices input:focus-visible + span {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }

  .hint {
    margin-bottom: 12px;
    color: var(--ink-soft);
  }

  .retry {
    align-self: flex-start;
  }

  .error {
    overflow-wrap: anywhere;
    padding: 8px 10px;
    border-radius: 3px;
    background: var(--alarm-ground);
    color: var(--alarm);
  }
</style>
