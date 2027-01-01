<script lang="ts">
  import { basename } from '$lib/thread/timeline/step-text'
  import DiffCounts from './DiffCounts.svelte'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import { editedPaths, toolRunSummary } from '$lib/thread/tool-run-summary'
  import type { TimelineItem } from '$lib/thread/timeline-types'
  import type { RowContext } from './context'
  import Fold from './Fold.svelte'
  import RowShell from './RowShell.svelte'
  import RunSteps from './RunSteps.svelte'
  import { runCollapses } from './tool-run'

  let {
    item,
    ctx,
  }: { item: Extract<TimelineItem, { kind: 'toolRun' }>; ctx: RowContext } =
    $props()

  const live = $derived(item.id === ctx.activeIds.run)
  const collapsed = $derived(runCollapses(item.steps, live))
</script>

<RowShell id={item.id} {ctx}>
  {#if collapsed}
    {@const edited = editedPaths(item.steps)}
    <Fold
      id={item.id}
      {ctx}
      class="group/run"
      odId="tool-run-summary"
      summaryClass="step-line cursor-pointer select-none hover:text-foreground"
    >
      {#snippet summary()}
        <ChevronRight
          class="size-3.5 shrink-0 transition-transform group-open/run:rotate-90"
          aria-hidden="true"
        />
        <span class="truncate">{toolRunSummary(item.steps)}</span>
      {/snippet}
      <div class="step-children mt-0.5">
        <RunSteps steps={item.steps} {ctx} {live} />
      </div>
    </Fold>
    {#if edited.length}
      <ul
        class="step-indent mt-1 flex flex-wrap gap-1"
        data-od-id="files-touched"
      >
        {#each edited as path (path)}
          {@const file = ctx.workspace?.diffFile(path)}
          <li>
            <button
              type="button"
              class="file-ref"
              title={path}
              aria-label="View diff for {path}"
              disabled={!ctx.workspace}
              onclick={() => ctx.workspace?.revealFile(path)}
            >
              {basename(path)}
              {#if file}
                <DiffCounts {file} />
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  {:else}
    <RunSteps steps={item.steps} {ctx} {live} />
  {/if}
</RowShell>
