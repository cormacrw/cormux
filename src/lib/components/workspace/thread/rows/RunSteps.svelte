<script lang="ts">
  import type { RunStep } from '$lib/thread/timeline-types'
  import type { RowContext } from './context'
  import StepRow from './StepRow.svelte'

  let {
    steps,
    ctx,
    live,
  }: { steps: RunStep[]; ctx: RowContext; live: boolean } = $props()
</script>

<ul>
  {#each steps as step, index (step.id)}
    <StepRow {step} prev={steps[index - 1]} {ctx} {live} />
  {/each}
</ul>
