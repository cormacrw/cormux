<!-- A permission the agent asked for, or a question it put to you: each has its own card. -->
<script lang="ts">
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import ApprovalCard from '../ApprovalCard.svelte'
  import QuestionCard from '../QuestionCard.svelte'
  import type { RowProps } from './context'
  import RowShell from './RowShell.svelte'

  let { item, ctx }: RowProps<'approval'> = $props()

  const Card = $derived(item.questions.length > 0 ? QuestionCard : ApprovalCard)
</script>

<RowShell id={item.id} {ctx} pop>
  <Card
    {item}
    nowMs={ctx.nowMs}
    timeLabel={formatThreadTime(item.atMs)}
    timeTitle={formatThreadTimeTitle(item.atMs)}
  />
</RowShell>
