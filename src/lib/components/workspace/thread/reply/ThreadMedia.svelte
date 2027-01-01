<script lang="ts">
  import { untrack } from 'svelte'
  import {
    resolveLocalMedia,
    resolvedMediaNow,
    type ResolvedMedia,
  } from '$lib/thread/reply/resolve-media'
  import FileWarning from '@lucide/svelte/icons/file-warning'
  import MediaLightbox from './MediaLightbox.svelte'

  let {
    source,
    alt,
    workdir,
    asOfMs,
  }: {
    /** The local path or file URL the agent referenced. */
    source: string
    alt: string
    /** The thread's worktree, for relative references. */
    workdir?: string
    /** When the reply was written, so it shows the file as it was then. */
    asOfMs?: number
  } = $props()

  let resolved = $state.raw<ResolvedMedia | null | undefined>(
    untrack(() => resolvedMediaNow(source, workdir, asOfMs)),
  )
  let expanded = $state(false)

  // Media seen before draws at its size in the first frame: a long thread unmounts rows off
  // screen, and a placeholder that grew as each came back made the list jump while scrolling.
  $effect(() => {
    let live = true
    // Read into a local, not back from `resolved`: reading it would make this effect re-run
    // on its own write.
    const now = resolvedMediaNow(source, workdir, asOfMs)
    resolved = now
    if (now) return
    void resolveLocalMedia(source, workdir, asOfMs).then((media) => {
      if (live) resolved = media
    })
    return () => {
      live = false
    }
  })

  const fileName = $derived(
    source
      .replace(/^file:\/\//, '')
      .split('/')
      .filter(Boolean)
      .pop() ?? source,
  )
  const caption = $derived(alt && alt !== fileName ? alt : '')
</script>

{#if resolved === undefined}
  <div
    class="my-2 flex h-24 max-w-[42rem] items-center justify-center rounded-lg border border-border bg-muted/40 text-xs text-muted-foreground"
    aria-label="Loading {fileName}"
  >
    {fileName}
  </div>
{:else if resolved === null}
  <p
    class="my-2 inline-flex max-w-[42rem] items-center gap-1.5 text-xs text-muted-foreground"
  >
    <FileWarning class="size-3.5 shrink-0" aria-hidden="true" />
    <span class="truncate" title={source}>{fileName} isn't available</span>
  </p>
{:else if resolved.kind === 'image'}
  <figure class="my-2 max-w-[42rem]">
    <button
      type="button"
      class="block w-full cursor-zoom-in overflow-hidden rounded-lg border border-border"
      aria-label="Enlarge {resolved.name}"
      onclick={() => (expanded = true)}
    >
      <!-- Its box is its size before it loads, so loading never moves the thread. -->
      <img
        src={resolved.url}
        alt={alt || resolved.name}
        width={resolved.width}
        height={resolved.height}
        style:aspect-ratio={resolved.width && resolved.height
          ? `${resolved.width} / ${resolved.height}`
          : undefined}
        class="block max-h-96 w-full object-contain"
        loading="lazy"
        decoding="async"
      />
    </button>
    {#if caption}
      <figcaption class="mt-1 text-xs text-muted-foreground">
        {caption}
      </figcaption>
    {/if}
  </figure>
  {#if expanded}
    <MediaLightbox
      src={resolved.url}
      alt={alt || resolved.name}
      name={resolved.name}
      onClose={() => (expanded = false)}
    />
  {/if}
{:else}
  <figure class="my-2 max-w-[42rem]">
    <video
      src={resolved.url}
      controls
      preload="metadata"
      class="block aspect-video max-h-96 w-full rounded-lg border border-border bg-black object-contain"
    >
      <track kind="captions" />
    </video>
    {#if caption}
      <figcaption class="mt-1 text-xs text-muted-foreground">
        {caption}
      </figcaption>
    {/if}
  </figure>
{/if}
