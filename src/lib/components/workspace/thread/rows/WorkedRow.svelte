<script lang="ts">
  import Clock from '@lucide/svelte/icons/clock'
  import { formatThreadTimeTitle } from '$lib/thread/thread-time'
  import { workedForLabel } from '$lib/thread/timeline/step-text'
  import type { TimelineItem } from '$lib/thread/timeline-types'
  import type { RowContext } from './context'
  import RowShell from './RowShell.svelte'

  let {
    item,
    ctx,
  }: { item: Extract<TimelineItem, { kind: 'worked' }>; ctx: RowContext } =
    $props()
</script>

<RowShell id={item.id} {ctx} pop>
  <div class="step-line" title={formatThreadTimeTitle(item.atMs)}>
    <Clock
      class="size-3.5 shrink-0 text-muted-foreground/80"
      aria-hidden="true"
    />
    <span class="shrink-0">{workedForLabel(item.startedAtMs, item.atMs)}</span>
  </div>
</RowShell>
