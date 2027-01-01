<script lang="ts">
  import { cn } from '$lib/utils'
  import { repos } from '$lib/state/repos.svelte'
  import { badgeColor, badgeLetter } from './repo-badge'

  type Props = {
    /** The repo whose thumbnail to show; without one (or before it loads) the letter shows. */
    repoId: string | null | undefined
    /** What the letter and its colour come from. */
    name: string
    /** Pixels on a side. */
    size?: number
    class?: string
  }

  let { repoId, name, size = 16, class: className }: Props = $props()

  const url = $derived(repos.thumbnailUrl(repoId))
  /** The URL that failed to load, so a missing file falls back to the letter. */
  let failed = $state<string | null>(null)
  const showImage = $derived(url !== null && failed !== url)
  const color = $derived(badgeColor(name))
</script>

<!-- Decoration beside the name it stands for, so screen readers skip it. -->
<span
  class={cn(
    'repo-badge relative inline-flex shrink-0 items-center justify-center overflow-hidden font-bold text-white select-none',
    className,
  )}
  style:width="{size}px"
  style:height="{size}px"
  style:border-radius="{size * 0.25}px"
  style:font-size="{Math.round(size * 0.6)}px"
  style:line-height="1"
  style:background={showImage
    ? undefined
    : `linear-gradient(to bottom, color-mix(in srgb, ${color} 80%, white), ${color})`}
  aria-hidden="true"
  data-od-id="repo-badge"
  data-thumbnail={showImage ? '' : undefined}
  data-letter={showImage ? undefined : badgeLetter(name)}
>
  {#if showImage && url}
    <img
      src={url}
      alt=""
      class="size-full object-cover"
      draggable="false"
      onerror={() => (failed = url)}
    />
  {/if}
</span>

<style>
  /* Drawn from the attribute, not written as text, so the badge adds nothing to the name
     beside it when that is read, copied or matched. */
  .repo-badge[data-letter]::before {
    content: attr(data-letter);
  }
</style>
