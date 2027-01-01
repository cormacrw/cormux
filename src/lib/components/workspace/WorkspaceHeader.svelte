<script lang="ts">
  import { windowDrag } from '$lib/primitives/window-drag'
  import { repos, shellDialogs, threads } from '$lib/state'
  import { appControls, controlApp } from '$lib/run-app/actions'
  import type { Workspace } from '$lib/state/workspaces.svelte'
  import GitConflictBanner from './GitConflictBanner.svelte'
  import WorkspaceBranchTag from './WorkspaceBranchTag.svelte'
  import WorkspaceMoreMenu from './WorkspaceMoreMenu.svelte'
  import WorkspacePrimaryAction from './WorkspacePrimaryAction.svelte'
  import EarlierThreadsPicker from './EarlierThreadsPicker.svelte'
  import WorkspaceTrayButtons from './WorkspaceTrayButtons.svelte'
  import WorkspaceRunControls from '../../run-app/components/WorkspaceRunControls.svelte'
  import { formatCost, totalCost } from '$lib/usage/usage'
  import {
    openWorkspaceEditor,
    openWorkspaceTerminal,
    startBranchReview,
  } from '$lib/workspace/worktree-actions'
  import InlineEdit from '$lib/primitives/InlineEdit.svelte'
  import RepoBadge from '$lib/components/repo/RepoBadge.svelte'
  import { commands } from '$lib/ipc'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import OpenInEditorButton from './OpenInEditorButton.svelte'

  let {
    workspace,
    titleRef = $bindable(),
  }: {
    workspace: Workspace
    titleRef?: HTMLHeadingElement | undefined
  } = $props()

  async function rename(name: string) {
    const result = await commands.renameWorkspace({
      workspaceId: workspace.id,
      name,
    })
    if (result.status === 'error') toastCoreError(result.error)
    return result.status === 'ok'
  }

  const repo = $derived(repos.getById(workspace.repoId))
  const runtime = $derived(workspace.runtime)
  const wsThreads = $derived(threads.forWorkspace(workspace.id))
  // What this work has cost, the threads it started included.
  const cost = $derived(
    totalCost(
      [
        ...wsThreads,
        ...wsThreads.flatMap((thread) => threads.childrenOf(thread.id)),
      ].map((thread) => thread.usage),
    ),
  )

  // Handled here rather than on the buttons, since most actions live in ⋯.
  function onKeydown(event: KeyboardEvent) {
    if (shellDialogs.allows(event, 'runApp')) {
      event.preventDefault()
      const { start } = appControls(workspace.id)
      if (start) void controlApp(workspace.id, start.action)
    } else if (shellDialogs.allows(event, 'reviewBranch')) {
      event.preventDefault()
      if (!workspace.reviewBlock) {
        void startBranchReview(workspace.id)
      }
    } else if (shellDialogs.allows(event, 'stopApp')) {
      event.preventDefault()
      void controlApp(workspace.id, 'stop')
    } else if (shellDialogs.allows(event, 'openTerminal')) {
      event.preventDefault()
      void openWorkspaceTerminal(workspace.id)
    } else if (shellDialogs.allows(event, 'openEditor')) {
      event.preventDefault()
      void openWorkspaceEditor(workspace.id)
    } else if (shellDialogs.allows(event, 'deleteWorkspace')) {
      event.preventDefault()
      shellDialogs.open('teardown', { workspaceId: workspace.id })
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<header
  class="flex flex-col"
  data-tauri-drag-region
  data-od-id="ws-header"
  use:windowDrag
>
  <div class="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
    <div class="flex min-w-0 flex-1 flex-col gap-0.5">
      <div class="flex min-w-0 items-center gap-2">
        <h1
          bind:this={titleRef}
          tabindex="-1"
          class="-ml-1.5 flex min-w-24 text-[15px] font-medium tracking-tight outline-none"
        >
          <InlineEdit
            value={workspace.name}
            label="Workspace name"
            onSave={rename}
            class="py-0.5"
          />
        </h1>
        <EarlierThreadsPicker workspaceId={workspace.id} />
        {#if cost != null}
          <p
            class="shrink-0 font-mono text-xs text-muted-foreground tabular-nums"
            data-od-id="ws-cost"
            title="What this workspace's agents have cost so far"
          >
            {formatCost(cost)}
          </p>
        {/if}
      </div>
      <div class="-ml-1.5 flex min-w-0 items-center gap-2">
        {#if repo?.name}
          <p
            class="flex min-w-0 shrink-0 items-center gap-1 px-1.5 py-0.5 text-xs text-muted-foreground"
            data-od-id="ws-repo"
          >
            <RepoBadge repoId={repo.id} name={repo.name} size={12} />
            <span class="sr-only">Repository</span>
            <span class="truncate">{repo.name}</span>
          </p>
        {/if}
        <WorkspaceBranchTag
          workspaceId={workspace.id}
          repoId={workspace.repoId}
          branch={workspace.branch}
        />
      </div>
    </div>

    <div
      class="flex flex-wrap items-center justify-end gap-2 max-md:w-full"
      data-od-id="ws-actions"
    >
      <WorkspaceTrayButtons {workspace} />
      <WorkspaceRunControls workspaceId={workspace.id} />
      <OpenInEditorButton workspaceId={workspace.id} />
      <WorkspaceMoreMenu {workspace} />
      <WorkspacePrimaryAction {workspace} />
    </div>
  </div>
  {#if runtime.conflict}
    <GitConflictBanner
      workspaceId={workspace.id}
      branch={workspace.branch}
      base={workspace.base}
      conflict={runtime.conflict}
    />
  {/if}
</header>
