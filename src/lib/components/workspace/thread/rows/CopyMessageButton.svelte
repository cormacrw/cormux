<!-- Copies a message's text; shown while its row (the nearest `group`) is hovered or focused. -->
<script lang="ts">
  import Check from '@lucide/svelte/icons/check'
  import Copy from '@lucide/svelte/icons/copy'
  import { copyFeedback } from '$lib/primitives/copy-feedback.svelte'

  let {
    text,
    title,
    class: className,
  }: { text: string; title?: string; class: string } = $props()

  const clipboard = copyFeedback()
</script>

<button
  type="button"
  class={[
    'inline-flex size-5 items-center justify-center rounded opacity-0 transition focus-visible:opacity-100 group-hover:opacity-100',
    className,
  ]}
  aria-label="Copy message"
  {title}
  onclick={() => clipboard.copy(text)}
>
  {#if clipboard.copied}
    <Check class="size-3" aria-hidden="true" />
  {:else}
    <Copy class="size-3" aria-hidden="true" />
  {/if}
</button>
