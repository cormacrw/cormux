<script lang="ts">
  import { textBesideMedia } from '$lib/thread/message-media'
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import type { RowProps } from './context'
  import CopyMessageButton from './CopyMessageButton.svelte'
  import MessageMediaTiles from './MessageMediaTiles.svelte'
  import RowShell from './RowShell.svelte'

  let { item, ctx }: RowProps<'user'> = $props()

  const clock = $derived(formatThreadTime(item.atMs))
  const media = $derived(item.media ?? [])
  const text = $derived(textBesideMedia(item.text, media))
</script>

<RowShell
  id={item.id}
  {ctx}
  pop
  origin="right bottom"
  class="flex flex-col items-end gap-1"
>
  {#if media.length}
    <div class="transition-opacity duration-300" class:opacity-60={item.queued}>
      <MessageMediaTiles {media} />
    </div>
  {/if}
  {#if text}
    <div
      class="group relative max-w-[min(100%,34rem)] transition-opacity duration-300"
      class:opacity-60={item.queued}
      data-queued={item.queued ? '' : undefined}
    >
      <div
        class="rounded-[18px] rounded-br-md user-bubble border border-[color-mix(in_oklch,var(--primary)_60%,white_10%)] px-3.5 py-2 text-sm leading-5"
        class:border-dashed={item.queued}
      >
        <p class="whitespace-pre-wrap">{text}</p>
      </div>
      <CopyMessageButton
        text={item.text}
        class="absolute top-1 right-1 text-primary-foreground/70 hover:text-primary-foreground"
      />
    </div>
  {/if}
  {#if item.queued}
    <p
      class="text-[11px] text-muted-foreground"
      title="The agent reads this at its next step. ⌥↵ cuts it off to send right away."
    >
      Queued · the agent reads it at its next step
    </p>
  {:else}
    <p
      class="text-[11px] text-muted-foreground"
      title={formatThreadTimeTitle(item.atMs)}
    >
      You{clock ? ` · ${clock}` : ''}
    </p>
  {/if}
</RowShell>
