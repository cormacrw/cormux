<!-- What a decided approval or question card says in place of its buttons. -->
<script lang="ts">
  import { approvalResolvedChip } from '$lib/approvals/payload'
  import { Badge } from '$lib/components/ui/badge'
  import type { TimelineItemOf } from '$lib/thread/timeline-types'
  import { cn } from '$lib/utils'

  let { item, nowMs }: { item: TimelineItemOf<'approval'>; nowMs: number } =
    $props()

  const chip = $derived(
    item.state === 'pending'
      ? null
      : approvalResolvedChip({ ...item, state: item.state }, nowMs),
  )
</script>

{#if chip}
  <Badge
    variant="outline"
    class={cn(
      item.state === 'approved' && 'border-emerald-500/40 text-emerald-700',
    )}
  >
    {chip}
  </Badge>
{/if}
