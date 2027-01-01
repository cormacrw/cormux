<script lang="ts">
  import { untrack } from 'svelte'
  import {
    resolveLocalMedia,
    resolvedMediaNow,
    type ResolvedMedia,
  } from '$lib/thread/reply/resolve-media'

  let {
    before,
    after,
    workdir,
    asOfMs,
  }: {
    before: string
    after: string
    workdir?: string
    /** When the reply was written, so it shows the files as they were then. */
    asOfMs?: number
  } = $props()

  // Both seen before: drawn at once, so a row coming back on screen doesn't grow.
  function landedPair(): [ResolvedMedia, ResolvedMedia] | null {
    const first = resolvedMediaNow(before, workdir, asOfMs)
    const second = resolvedMediaNow(after, workdir, asOfMs)
    return first && second ? [first, second] : null
  }

  let images = $state.raw<[ResolvedMedia, ResolvedMedia] | null>(
    untrack(landedPair),
  )
  let split = $state(50)

  $effect(() => {
    const sources = [before, after]
    let stale = false
    const now = landedPair()
    images = now
    if (now) return
    void Promise.all(
      sources.map((source) => resolveLocalMedia(source, workdir, asOfMs)),
    ).then(([first, second]) => {
      if (!stale && first && second) images = [first, second]
    })
    return () => {
      stale = true
    }
  })
</script>

{#if images}
  <figure class="reply-card reply-compare" data-od-id="reply-compare">
    <div class="relative overflow-hidden">
      <img
        src={images[1].url}
        alt="After"
        width={images[1].width}
        height={images[1].height}
        style:aspect-ratio={images[1].width && images[1].height
          ? `${images[1].width} / ${images[1].height}`
          : undefined}
        class="block h-auto w-full"
        decoding="async"
      />
      <img
        src={images[0].url}
        alt="Before"
        class="absolute inset-0 block size-full object-cover"
        decoding="async"
        style:clip-path="inset(0 {100 - split}% 0 0)"
      />
      <span class="reply-compare-rule" style:left="{split}%"></span>
      <span class="reply-compare-tag left-2">Before</span>
      <span class="reply-compare-tag right-2">After</span>
      <input
        type="range"
        min="0"
        max="100"
        bind:value={split}
        aria-label="Compare before and after"
        class="absolute inset-0 size-full cursor-ew-resize opacity-0"
      />
    </div>
  </figure>
{/if}
