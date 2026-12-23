<script lang="ts" module>
  const SHAPES = {
    // A branch leaving a trunk.
    worktree: "M4.5 2.5v11M4.5 9.5c0-3 7-1.5 7-5M11.5 4.5v-2",
    // A running program: a prompt in a frame.
    process: "M1.5 3h13v10h-13zM4.5 6l2 2-2 2M8.5 10h3",
    chevron: "M6 3.5 10.5 8 6 12.5",
    refresh: "M13.5 8a5.5 5.5 0 1 1-1.7-4M13.5 1.8V5h-3.2",
    settings: "M1.5 4.5h7M12.5 4.5h2M1.5 11.5h2M7.5 11.5h7M8.5 2.5v4M12.5 2.5v4h-4v-4zM3.5 9.5h4v4h-4z",
    search: "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9ZM10.4 10.4l3.6 3.6",
    close: "m3.5 3.5 9 9M12.5 3.5l-9 9",
    check: "m2.5 8.5 3.5 3.5 7.5-8",
  };
</script>

<script lang="ts">
  let { name }: { name: keyof typeof SHAPES } = $props();
</script>

<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
  <path d={SHAPES[name]} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
</style>
