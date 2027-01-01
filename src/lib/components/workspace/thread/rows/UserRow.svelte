<script lang="ts">
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import type { RowProps } from './context'
  import CopyMessageButton from './CopyMessageButton.svelte'
  import RowShell from './RowShell.svelte'

  let { item, ctx }: RowProps<'user'> = $props()

  const clock = $derived(formatThreadTime(item.atMs))
</script>

<RowShell
  id={item.id}
  {ctx}
  pop
  origin="right bottom"
  class="flex flex-col items-end gap-1"
>
  <div class="group relative max-w-[min(100%,34rem)]">
    <div
      class="rounded-[18px] rounded-br-md user-bubble border border-[color-mix(in_oklch,var(--primary)_60%,white_10%)] px-3.5 py-2 text-sm leading-5"
    >
      <p class="whitespace-pre-wrap">{item.text}</p>
    </div>
    <CopyMessageButton
      text={item.text}
      class="absolute top-1 right-1 text-primary-foreground/70 hover:text-primary-foreground"
    />
  </div>
  <p
    class="text-[11px] text-muted-foreground"
    title={formatThreadTimeTitle(item.atMs)}
  >
    You{clock ? ` · ${clock}` : ''}
  </p>
</RowShell>
