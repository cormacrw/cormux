<script lang="ts">
  import type { Workspace } from '$lib/state/workspaces.svelte'
  import { workspacePr } from '$lib/changes/workspace-pr'
  import { shellDialogs } from '$lib/state'
  import { openExternal } from '$lib/feedback/open-external'

  let {
    workspace,
  }: {
    workspace: Workspace
  } = $props()

  const branchPr = $derived(workspacePr(workspace))
  const prUrl = $derived(branchPr?.url ?? null)

  const primaryDisabled = $derived(Boolean(branchPr && !prUrl))

  function onKeydown(event: KeyboardEvent) {
    if (!shellDialogs.allows(event, 'primaryAction')) return
    event.preventDefault()
    if (!primaryDisabled) onPrimaryClick()
  }

  function onPrimaryClick() {
    if (branchPr && prUrl) {
      void openExternal(prUrl)
      return
    }
    if (workspace.createPrBlock == null) {
      shellDialogs.open('createPr', { workspaceId: workspace.id })
    }
  }
</script>

<!-- No button here: the workspace's PR shows in the sidebar row and in Stack, and ⌘P still
     opens it, or starts one. -->
<svelte:window onkeydown={onKeydown} />
