<script lang="ts">
  import { Button } from '$lib/components/ui/button'
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { commands } from '$lib/ipc'
  import { appControls, controlApp } from '$lib/run-app/actions'
  import { keyboardLayers } from '$lib/keyboard/layers.svelte'
  import { shortcutAria, shortcutLabel } from '$lib/keyboard/shortcuts'
  import { shellDialogs, workspaceUi } from '$lib/state'
  import type { Workspace } from '$lib/state/workspaces.svelte'
  import {
    openWorkspaceTerminal,
    startBranchReview,
  } from '$lib/workspace/worktree-actions'
  import Ellipsis from '@lucide/svelte/icons/ellipsis'
  import GitMerge from '@lucide/svelte/icons/git-merge'
  import Play from '@lucide/svelte/icons/play'
  import ScanSearch from '@lucide/svelte/icons/scan-search'
  import Square from '@lucide/svelte/icons/square'
  import SquareTerminal from '@lucide/svelte/icons/square-terminal'
  import Terminal from '@lucide/svelte/icons/terminal'
  import Trash2 from '@lucide/svelte/icons/trash-2'

  let { workspace }: { workspace: Workspace } = $props()

  const workspaceId = $derived(workspace.id)
  // Whether Review may start is the core's `reviewBlock`; this only hides the item where it
  // could never apply.
  const showReview = $derived(workspace.kind !== 'review')
  // A review workspace's branch is Cormux's own copy of someone's PR; it never merges.
  const showDeleteWhenMerged = $derived(
    workspace.kind !== 'review' && workspace.ownThreadId != null,
  )

  async function setDeleteWhenMerged(on: boolean) {
    const threadId = workspace.ownThreadId
    if (!threadId) return
    const result = await commands.setDeleteWhenMerged(threadId, on)
    if (result.status === 'error') toastCoreError(result.error)
  }

  let open = $state(false)
  let triggerEl = $state<HTMLButtonElement | null>(null)

  const controls = $derived(appControls(workspaceId))
  const popoverHandle = {
    close: () => {
      open = false
    },
    restoreFocus: () => {
      triggerEl?.focus()
    },
  }

  $effect(() => {
    if (!open) return
    keyboardLayers.claimPopover(popoverHandle)
    return () => keyboardLayers.releasePopover(popoverHandle)
  })

  function closeAndRun(action: () => void) {
    open = false
    action()
  }

  function onKeydown(event: KeyboardEvent) {
    if (!shellDialogs.allows(event, 'moreActions')) return
    event.preventDefault()
    open = !open
  }
</script>

<svelte:window onkeydown={onKeydown} />

<DropdownMenu.Root bind:open>
  <DropdownMenu.Trigger>
    {#snippet child({ props })}
      <Button
        {...props}
        bind:ref={triggerEl}
        variant="secondary"
        size="default"
        class="w-8 px-0"
        aria-label="More workspace actions"
        aria-keyshortcuts={shortcutAria('moreActions')}
        title="More actions ({shortcutLabel('moreActions')})"
        aria-haspopup="menu"
        aria-controls="ws-more"
        data-od-id="ws-more"
      >
        <Ellipsis class="size-4" aria-hidden="true" />
      </Button>
    {/snippet}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content align="end" id="ws-more" class="w-60">
    <DropdownMenu.Group>
      <DropdownMenu.Item
        onclick={() => closeAndRun(() => workspaceUi.toggleTray('output'))}
      >
        <Terminal class="size-4" aria-hidden="true" />
        Output
        <DropdownMenu.Shortcut
          >{shortcutLabel('toggleOutput')}</DropdownMenu.Shortcut
        >
      </DropdownMenu.Item>
      {#if controls.start}
        {@const { action, enabled } = controls.start}
        <DropdownMenu.Item
          disabled={!enabled}
          onclick={() => void controlApp(workspaceId, action)}
        >
          <Play class="size-4" aria-hidden="true" />
          Run
          <DropdownMenu.Shortcut
            >{shortcutLabel('runApp')}</DropdownMenu.Shortcut
          >
        </DropdownMenu.Item>
      {:else}
        <DropdownMenu.Item onclick={() => void controlApp(workspaceId, 'stop')}>
          <Square class="size-4" aria-hidden="true" />
          Stop app
          <DropdownMenu.Shortcut
            >{shortcutLabel('stopApp')}</DropdownMenu.Shortcut
          >
        </DropdownMenu.Item>
      {/if}
    </DropdownMenu.Group>
    <DropdownMenu.Separator />
    <DropdownMenu.Item
      onclick={() => closeAndRun(() => void openWorkspaceTerminal(workspaceId))}
    >
      <SquareTerminal class="size-4" aria-hidden="true" />
      Open in Terminal
      <DropdownMenu.Shortcut
        >{shortcutLabel('openTerminal')}</DropdownMenu.Shortcut
      >
    </DropdownMenu.Item>
    {#if showReview}
      <DropdownMenu.Item
        disabled={workspace.reviewBlock != null}
        title={workspace.reviewBlock ?? undefined}
        onclick={() => closeAndRun(() => void startBranchReview(workspaceId))}
      >
        <ScanSearch class="size-4" aria-hidden="true" />
        Review changes
        <DropdownMenu.Shortcut
          >{shortcutLabel('reviewBranch')}</DropdownMenu.Shortcut
        >
      </DropdownMenu.Item>
    {/if}
    {#if showDeleteWhenMerged}
      <DropdownMenu.Separator />
      <DropdownMenu.CheckboxItem
        checked={workspace.deleteWhenMerged}
        onCheckedChange={(on) => void setDeleteWhenMerged(on)}
        closeOnSelect={false}
        title="Deletes the worktree and branch once the pull request is merged on GitHub. Skipped if there are uncommitted changes."
        data-od-id="ws-delete-when-merged"
      >
        <GitMerge class="size-4" aria-hidden="true" />
        Delete once merged
      </DropdownMenu.CheckboxItem>
    {/if}
    <DropdownMenu.Item
      variant="destructive"
      onclick={() =>
        closeAndRun(() => shellDialogs.open('teardown', { workspaceId }))}
    >
      <Trash2 class="size-4" aria-hidden="true" />
      Delete workspace…
      <DropdownMenu.Shortcut
        >{shortcutLabel('deleteWorkspace')}</DropdownMenu.Shortcut
      >
    </DropdownMenu.Item>
  </DropdownMenu.Content>
</DropdownMenu.Root>
