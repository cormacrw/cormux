<!--
  The folders a repo copies from its main checkout into each new worktree before setup runs, so
  setup finds what an install or build already made. Cormux doesn't know what's in them; it
  offers the folders git ignores in the checkout, and you pick.
-->
<script lang="ts">
  import { onDestroy } from 'svelte'
  import Plus from '@lucide/svelte/icons/plus'
  import { Button } from '$lib/components/ui/button'
  import { Textarea } from '$lib/components/ui/textarea'
  import { commands } from '$lib/ipc'
  import type { RepoRecord } from '$lib/ipc/bindings'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { refreshSnapshot } from '$lib/core/sync'
  import { debouncedSaves } from '$lib/primitives/debounced-saves'

  const PLACEHOLDER = ['node_modules', 'target'].join('\n')

  let { repo, hintId }: { repo: RepoRecord; hintId: string } = $props()

  /** What's typed, shown until you leave the field so a save's refresh can't jump the caret. */
  let draft = $state<string | null>(null)
  let suggested = $state<string[]>([])

  const saves = debouncedSaves()
  onDestroy(() => saves.flushAll())

  const value = $derived(draft ?? repo.copyPaths)
  const listed = $derived(
    new Set(
      value
        .split('\n')
        .map((line) => line.trim().replace(/\/+$/, ''))
        .filter(Boolean),
    ),
  )
  const offered = $derived(suggested.filter((folder) => !listed.has(folder)))

  // Every refresh hands down a new repo object; look again only for a different repo.
  const repoId = $derived(repo.id)
  $effect(() => {
    void loadSuggestions(repoId)
  })

  async function loadSuggestions(id: string) {
    const result = await commands.suggestRepoCopyPaths(id)
    if (id !== repoId || result.status !== 'ok') return
    suggested = result.data
  }

  async function persist(next: string) {
    const result = await commands.setRepoCopyPaths({
      repoId: repo.id,
      copyPaths: next,
    })
    if (result.status === 'error') toastCoreError(result.error)
  }

  function type(next: string) {
    draft = next
    saves.schedule('copy', () => void persist(next))
  }

  async function finish() {
    const pending = saves.cancel('copy')
    if (draft === null) return
    if (pending) await persist(draft)
    await refreshSnapshot()
    draft = null
  }

  async function add(folder: string) {
    saves.cancel('copy')
    const lines = value.trimEnd()
    await persist(lines ? `${lines}\n${folder}` : folder)
    await refreshSnapshot()
    draft = null
  }
</script>

<div class="field space-y-1.5">
  <label class="text-sm font-medium" for="copy-{repo.id}">
    Copy from the main checkout
  </label>
  <Textarea
    id="copy-{repo.id}"
    rows={3}
    spellcheck={false}
    autocomplete="off"
    class="font-mono text-xs"
    placeholder={PLACEHOLDER}
    aria-describedby={hintId}
    {value}
    oninput={(event) => type(event.currentTarget.value)}
    onblur={() => void finish()}
  />
  {#if offered.length}
    <div
      class="flex flex-wrap items-center gap-1.5"
      data-od-id="settings-repo-copy-suggestions"
    >
      <span class="text-xs text-muted-foreground">Ignored by git here:</span>
      {#each offered as folder (folder)}
        <Button
          type="button"
          variant="outline"
          size="sm"
          class="h-6 gap-1 px-2 font-mono text-xs"
          aria-label="Copy {folder} into new worktrees"
          onclick={() => void add(folder)}
        >
          <Plus class="size-3" aria-hidden="true" />
          {folder}
        </Button>
      {/each}
    </div>
  {/if}
  <p class="field-hint text-xs text-muted-foreground" id={hintId}>
    Cloned into each new worktree before setup runs, so installs and builds
    start from what's already here. One folder per line, from the repo's root.
    Clones share disk space until a file changes.
  </p>
</div>
