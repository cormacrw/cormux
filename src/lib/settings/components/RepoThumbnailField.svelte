<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import ImageIcon from '@lucide/svelte/icons/image'
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle'
  import X from '@lucide/svelte/icons/x'
  import { Button } from '$lib/components/ui/button'
  import RepoBadge from '$lib/components/repo/RepoBadge.svelte'
  import { commands } from '$lib/ipc'
  import type { RepoRecord } from '$lib/ipc/bindings'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { refreshSnapshot } from '$lib/core/sync'

  let { repo, hintId }: { repo: RepoRecord; hintId: string } = $props()

  /** While the core crops and saves a pick, so a second click can't race it. */
  let saving = $state(false)

  async function save(path: string | null) {
    saving = true
    try {
      const result = await commands.setRepoThumbnail({ repoId: repo.id, path })
      if (result.status === 'error') {
        toastCoreError(result.error)
        return
      }
      await refreshSnapshot()
    } finally {
      saving = false
    }
  }

  async function choose() {
    const picked = await open({
      multiple: false,
      directory: false,
      title: `Thumbnail for ${repo.name}`,
      filters: [
        { name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'] },
      ],
    })
    if (typeof picked === 'string') await save(picked)
  }
</script>

<div class="field space-y-1.5">
  <span class="block text-sm font-medium" id="repo-thumbnail-label-{repo.id}"
    >Thumbnail</span
  >
  <div class="flex items-center gap-3">
    <RepoBadge repoId={repo.id} name={repo.name} size={40} />
    <Button
      type="button"
      variant="outline"
      size="sm"
      class="gap-1.5"
      disabled={saving}
      aria-describedby={hintId}
      data-od-id="repo-thumbnail-choose"
      onclick={() => void choose()}
    >
      {#if saving}
        <LoaderCircleIcon class="size-3.5 animate-spin" aria-hidden="true" />
      {:else}
        <ImageIcon class="size-3.5" aria-hidden="true" />
      {/if}
      {repo.thumbnail ? 'Change image…' : 'Choose image…'}
    </Button>
    {#if repo.thumbnail}
      <Button
        type="button"
        variant="ghost"
        size="sm"
        class="gap-1"
        disabled={saving}
        data-od-id="repo-thumbnail-remove"
        onclick={() => void save(null)}
      >
        <X class="size-3.5" aria-hidden="true" />
        Remove
      </Button>
    {/if}
  </div>
  <p class="field-hint text-xs text-muted-foreground" id={hintId}>
    Shown next to the repo's name here and on your iPhone. It's cropped to a
    square from the middle. Without one, the repo shows its first letter.
  </p>
</div>
