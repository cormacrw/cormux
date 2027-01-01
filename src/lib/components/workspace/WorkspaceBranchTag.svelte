<script lang="ts">
  import { tick } from 'svelte'
  import { Button } from '$lib/components/ui/button'
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu'
  import * as Command from '$lib/components/ui/command'
  import Check from '@lucide/svelte/icons/check'
  import GitBranch from '@lucide/svelte/icons/git-branch'
  import Plus from '@lucide/svelte/icons/plus'
  import { buildBranchPickerList } from '$lib/workspace/branch-picker'
  import {
    switchWorkspaceBranch,
    createWorkspaceBranch,
    renameWorkspaceBranch,
  } from '$lib/workspace/git-actions'
  import { commands } from '$lib/ipc'
  import { shellDialogs } from '$lib/state/shell-dialogs.svelte'
  import InlineEdit from '$lib/primitives/InlineEdit.svelte'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { workspaces } from '$lib/state'
  import type { RepoBranch } from '$lib/ipc/bindings'

  let {
    workspaceId,
    repoId,
    branch,
  }: {
    workspaceId: string
    repoId: string
    branch: string
  } = $props()

  let open = $state(false)
  let query = $state('')
  let repoBranches = $state<RepoBranch[]>([])
  let loadingBranches = $state(false)
  let branchEl = $state<HTMLButtonElement | undefined>()
  let newBranchName = $state('')

  const lockReason = $derived(
    workspaces.getById(workspaceId)?.branchLock ?? null,
  )
  const locked = $derived(lockReason != null)

  const pickerItems = $derived(
    buildBranchPickerList({ current: branch, branches: repoBranches }),
  )

  const filteredItems = $derived.by(() => {
    const q = query.trim().toLowerCase()
    if (!q) return pickerItems
    return pickerItems.filter((item) => item.name.toLowerCase().includes(q))
  })

  async function loadBranches() {
    loadingBranches = true
    const result = await commands.listRepoBranches(repoId)
    loadingBranches = false
    if (result.status === 'ok') {
      repoBranches = result.data.branches
    } else {
      toastCoreError(result.error)
    }
  }

  $effect(() => {
    if (open && repoId) {
      void loadBranches()
    }
  })

  async function pickBranch(name: string) {
    open = false
    query = ''
    await tick()
    branchEl?.focus()
    if (name === branch) return
    await switchWorkspaceBranch(workspaceId, name)
  }

  async function submitNewBranch() {
    const name = newBranchName.trim()
    if (!name) return
    open = false
    newBranchName = ''
    query = ''
    await tick()
    branchEl?.focus()
    await createWorkspaceBranch(workspaceId, name)
  }

  function onKeydown(event: KeyboardEvent) {
    if (!shellDialogs.allows(event, 'switchBranch')) return
    event.preventDefault()
    if (!locked) open = !open
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="flex min-w-0 items-center" data-od-id="ws-branch-line">
  {#if locked}
    <span class="sr-only">, locked. {lockReason}</span>
  {:else}
    <DropdownMenu.Root bind:open>
      <DropdownMenu.Trigger>
        {#snippet child({ props })}
          <!-- No visible control: ⌘B opens the menu, anchored under the branch. -->
          <span
            {...props}
            tabindex="-1"
            aria-hidden="true"
            data-od-id="ws-branch"
            class="pointer-events-none h-5 w-0 shrink-0"
          ></span>
        {/snippet}
      </DropdownMenu.Trigger>
      <DropdownMenu.Content
        id="ws-branch-menu"
        align="start"
        class="w-[min(100vw-2rem,20rem)] p-0"
        role="menu"
        aria-label="Switch branch"
      >
        <DropdownMenu.Label class="px-3 py-2 text-xs font-medium">
          Switch branch
        </DropdownMenu.Label>
        <Command.Root shouldFilter={false} class="border-0 shadow-none">
          <Command.Input
            bind:value={query}
            placeholder="Search branches…"
            class="h-9"
          />
          <Command.List class="max-h-[280px] min-w-[280px]">
            {#if loadingBranches}
              <Command.Empty>Loading branches…</Command.Empty>
            {:else if filteredItems.length === 0}
              <Command.Empty>No branches match</Command.Empty>
            {:else}
              <Command.Group>
                {#each filteredItems as item (item.name)}
                  {@const meta = item.meta}
                  <Command.Item
                    value={item.name}
                    disabled={item.disabled}
                    role="menuitemradio"
                    aria-checked={item.checked}
                    aria-disabled={item.disabled}
                    onSelect={() => {
                      if (!item.disabled) void pickBranch(item.name)
                    }}
                    class="flex gap-2 font-mono text-xs"
                  >
                    <span class="flex w-4 shrink-0 justify-center">
                      {#if item.checked}
                        <Check class="size-3.5" aria-hidden="true" />
                      {/if}
                    </span>
                    <span class="min-w-0 flex-1 truncate">{item.name}</span>
                    {#if meta}
                      <span
                        class="shrink-0 text-[10px] uppercase tracking-wide text-muted-foreground"
                      >
                        {meta}
                      </span>
                    {/if}
                  </Command.Item>
                {/each}
              </Command.Group>
            {/if}
          </Command.List>
        </Command.Root>
        <div class="flex gap-2 border-t border-border/60 p-2">
          <input
            type="text"
            bind:value={newBranchName}
            placeholder="New branch name"
            class="min-w-0 flex-1 rounded-md border border-input bg-background px-2 py-1 font-mono text-xs"
            onkeydown={(event) => {
              if (event.key === 'Enter') void submitNewBranch()
            }}
          />
          <Button
            size="sm"
            variant="secondary"
            class="shrink-0 gap-1"
            disabled={!newBranchName.trim()}
            onclick={() => void submitNewBranch()}
          >
            <Plus class="size-3.5" aria-hidden="true" />
            Create
          </Button>
        </div>
      </DropdownMenu.Content>
    </DropdownMenu.Root>
  {/if}
  <InlineEdit
    bind:ref={branchEl}
    value={branch}
    label="Branch"
    disabled={locked}
    disabledReason={lockReason}
    onSave={(name) => renameWorkspaceBranch(workspaceId, name)}
    class="max-w-[28rem] py-0.5 font-mono text-xs text-muted-foreground enabled:hover:text-foreground"
  >
    {#snippet icon()}
      <GitBranch class="size-3 shrink-0" aria-hidden="true" />
    {/snippet}
  </InlineEdit>
</div>
