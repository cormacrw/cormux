<script lang="ts">
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import type { TimelineRow } from '$lib/thread/timeline-types'
  import type { RowContext } from './context'
  import { popIn } from './pop-in'

  let {
    row,
    ctx,
  }: { row: Extract<TimelineRow, { kind: 'speaker' }>; ctx: RowContext } =
    $props()

  const clock = $derived(formatThreadTime(row.atMs))
</script>

<li
  class="flex items-center gap-1 py-1 text-xs text-muted-foreground"
  aria-hidden="true"
  data-od-id="speaker"
  use:ctx.trackRow={row.id}
  use:popIn={{ entries: ctx.entries, key: row.id }}
>
  {#if row.model}
    <span class="font-medium text-foreground">{row.model}</span>
  {/if}
  {#if clock}
    <span
      class="text-muted-foreground/80"
      title={formatThreadTimeTitle(row.atMs)}
      >{row.model ? '· ' : ''}{clock}</span
    >
  {/if}
</li>
