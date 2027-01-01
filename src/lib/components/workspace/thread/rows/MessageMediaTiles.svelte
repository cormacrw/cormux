<script lang="ts">
  import { convertFileSrc } from '@tauri-apps/api/core'
  import type { MessageMedia } from '$lib/ipc/bindings'
  import ImageIcon from '@lucide/svelte/icons/image'
  import Play from '@lucide/svelte/icons/play'
  import MediaLightbox from '../reply/MediaLightbox.svelte'

  let { media }: { media: MessageMedia[] } = $props()

  let open = $state.raw<MessageMedia | null>(null)
</script>

<!-- Every tile is the same fixed size, so the row's height is final before any thumbnail loads. -->
<div
  class="flex max-w-[min(100%,34rem)] flex-wrap justify-end gap-1.5"
  data-od-id="message-media"
>
  {#each media as item, index (index)}
    <button
      type="button"
      class="relative size-20 shrink-0 cursor-zoom-in overflow-hidden rounded-xl border border-border bg-muted"
      aria-label="Open {item.name}"
      title={item.name}
      onclick={() => (open = item)}
    >
      {#if item.thumbnail}
        <img
          src={convertFileSrc(item.thumbnail)}
          alt=""
          width="80"
          height="80"
          draggable="false"
          decoding="async"
          class="size-full object-cover"
        />
      {:else if item.kind === 'image'}
        <span
          class="grid size-full place-items-center text-muted-foreground"
          aria-hidden="true"
        >
          <ImageIcon class="size-5" />
        </span>
      {:else}
        <span class="block size-full bg-neutral-800" aria-hidden="true"></span>
      {/if}
      {#if item.kind === 'video'}
        <span
          class="absolute inset-0 grid place-items-center"
          aria-hidden="true"
        >
          <span
            class="grid size-7 place-items-center rounded-full bg-black/55 text-white backdrop-blur-sm"
          >
            <Play class="ml-0.5 size-3.5 fill-current" />
          </span>
        </span>
      {/if}
    </button>
  {/each}
</div>
{#if open}
  <MediaLightbox
    src={convertFileSrc(open.path)}
    alt={open.name}
    name={open.name}
    kind={open.kind}
    onClose={() => (open = null)}
  />
{/if}
