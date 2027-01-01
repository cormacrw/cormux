<script lang="ts">
  import type { Thread } from '$lib/state/threads.svelte'
  import type { Workspace } from '$lib/state/workspaces.svelte'
  let {
    thread,
    workspace,
  }: {
    thread: Thread
    workspace: Workspace
  } = $props()

  const summary = $derived(
    thread.ownRole === 'lead' ? workspace.summary?.trim() : undefined,
  )
</script>

{#if summary}
  <header class="thread-intro pb-2" data-od-id="thread-intro">
    <div
      class="rounded-md border border-border/60 bg-muted/20 px-3 py-2 text-sm text-muted-foreground"
    >
      <p class="text-foreground/90">{workspace.summary}</p>
    </div>
  </header>
{/if}
