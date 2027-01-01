<!--
  One step of a tool run, drawn the same way whatever it is: icon, title, detail, then how it's
  doing, with its time on hover. A subagent's own steps draw with this too, a level in. Steps
  whose full text doesn't fit on the line open to show it.
-->
<script lang="ts">
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import { basename, editPath, stepText } from '$lib/thread/timeline/step-text'
  import { agentIsRunning, type RunStep } from '$lib/thread/timeline-types'
  import { cn } from '$lib/utils'
  import RunSummaryCard from '../reply/RunSummaryCard.svelte'
  import type { RowContext } from './context'
  import DiffCounts from './DiffCounts.svelte'
  import { ICONS } from './icons'
  import { popIn } from './pop-in'
  import { iconTone, newChips, stepStatus, toolIcon } from './tool-run'
  import StepRow from './StepRow.svelte'

  let {
    step,
    prev,
    ctx,
    live,
    nested = false,
  }: {
    step: RunStep
    prev: RunStep | undefined
    ctx: RowContext
    live: boolean
    nested?: boolean
  } = $props()

  const Icon = $derived(ICONS[toolIcon(step)])
  const text = $derived(stepText(step))
  const edit = $derived(
    step.kind === 'tool' && step.role.kind === 'edit'
      ? { verb: step.role.verb, path: editPath(step) }
      : null,
  )
  const chips = $derived(newChips(step, prev))
  const status = $derived(stepStatus(step, live))
  const failed = $derived(step.kind === 'tool' && step.status === 'failed')
  const clock = $derived(formatThreadTime(step.atMs))
  // The line shows the detail cut short or on one line; anything more opens below it.
  const expandable = $derived(
    !!text.full && (text.full.includes('\n') || !!text.detail?.endsWith('…')),
  )
  const children = $derived(step.kind === 'tool' ? step.children : undefined)
</script>

{#snippet line()}
  <Icon
    class={cn('size-3.5 shrink-0', iconTone(step, live))}
    aria-hidden="true"
  />
  {#if edit}
    <span class="shrink-0 text-foreground/80">{edit.verb}</span>
    {#if edit.path}
      {@const file = ctx.workspace.diffFile(edit.path)}
      <button
        type="button"
        class="min-w-0 truncate font-mono text-[11px] text-primary-ink underline-offset-2 hover:underline disabled:cursor-default disabled:no-underline"
        title={edit.path}
        aria-label="View diff for {edit.path}"
        onclick={() => ctx.workspace.revealFile(edit.path)}
      >
        {basename(edit.path)}
      </button>
      {#if file}
        <span class="shrink-0 font-mono text-[11px]"><DiffCounts {file} /></span
        >
      {/if}
    {:else}
      <span class="shrink-0">a file</span>
    {/if}
  {:else}
    <span class="shrink-0 text-foreground/80">{text.title}</span>
    {#if text.detail && text.detail !== text.title}
      <span
        class="min-w-0 truncate font-mono text-[11px]"
        title={text.full ?? text.detail}>{text.detail}</span
      >
    {/if}
  {/if}
  {#each chips as chip (chip.label)}
    <span class="shrink-0 text-muted-foreground/70">· {chip.label}</span>
  {/each}
  {#if status}
    <span
      class={cn(
        'shrink-0',
        failed ? 'text-destructive' : 'text-muted-foreground/70',
      )}
      data-od-id="step-status">· {status}</span
    >
  {/if}
  {#if expandable}
    <ChevronRight
      class="size-3 shrink-0 text-muted-foreground/70 opacity-0 transition group-hover/line:opacity-100 group-open/step:rotate-90 group-open/step:opacity-100"
      aria-hidden="true"
    />
  {/if}
  <span class="min-w-2 flex-1" aria-hidden="true"></span>
  {#if clock && !nested}
    <!-- The full time is on the clock alone: a title on the whole step lay over every step of
         the run, and the native tooltip then stayed up as the pointer moved down it. -->
    <span
      title={formatThreadTimeTitle(step.atMs)}
      class="shrink-0 text-[11px] text-muted-foreground/70 opacity-0 transition-opacity group-hover/line:opacity-100"
      >{clock}</span
    >
  {/if}
{/snippet}

<li
  class="min-w-0"
  data-od-id="run-step"
  data-status={step.kind === 'tool' ? step.status : undefined}
  use:popIn={{ entries: ctx.entries, key: nested ? undefined : step.id }}
>
  {#if expandable}
    <details class="group/step">
      <summary
        class="step-line group/line cursor-pointer select-none hover:text-foreground"
      >
        {@render line()}
      </summary>
      <pre
        class="step-indent mt-1 mb-1.5 max-h-40 max-w-[42rem] overflow-auto rounded-lg bg-muted px-2.5 py-2 font-mono text-(length:--code-font-size) whitespace-pre-wrap text-muted-foreground">{text.full}</pre>
    </details>
  {:else}
    <div class="step-line group/line">{@render line()}</div>
  {/if}
  {#if step.kind === 'tool' && step.run && step.output}
    <div class="step-indent mt-1 mb-1.5 max-w-[42rem] text-sm">
      <RunSummaryCard data={{ summary: step.run, output: step.output }} />
    </div>
  {/if}
  {#if children?.length}
    <ul class="step-children" data-od-id="subagent-steps">
      {#each children as child, index (child.id)}
        <StepRow
          step={child}
          prev={children[index - 1]}
          {ctx}
          live={live || agentIsRunning(step)}
          nested
        />
      {/each}
    </ul>
  {/if}
</li>
