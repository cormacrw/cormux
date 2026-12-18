<!-- What the thread's sub-threads reported to it: a card each, never the prompt the engine got. -->
<script lang="ts">
  import Reply from '@lucide/svelte/icons/reply'
  import { openWorkspaceThread } from '$lib/nav/open'
  import { threads } from '$lib/state/threads.svelte'
  import { reportHeading, reportStanding } from '$lib/thread/thread-report'
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import type { TimelineItem } from '$lib/thread/timeline-types'
  import ReplyMarkdown from '../reply/ReplyMarkdown.svelte'
  import type { RowContext } from './context'
  import RowShell from './RowShell.svelte'

  let {
    item,
    ctx,
  }: { item: Extract<TimelineItem, { kind: 'reports' }>; ctx: RowContext } =
    $props()

  const clock = $derived(formatThreadTime(item.atMs))

  const TONE = {
    quiet: 'text-muted-foreground',
    attention: 'text-warning',
    failed: 'text-destructive',
  }
</script>

<RowShell id={item.id} {ctx} pop class="flex flex-col gap-2">
  {#each item.reports as report (report.thread_id)}
    {@const standing = reportStanding(report)}
    <!-- Still open, so the heading leads to it; a closed thread's report is all that's left. -->
    {@const thread = threads.getById(report.thread_id)}
    <article
      class="max-w-[42rem] rounded-lg border border-border bg-muted/30"
      data-od-id="thread-report"
      title={formatThreadTimeTitle(item.atMs)}
    >
      <header
        class="flex min-w-0 items-center gap-1.5 border-b border-border px-3 py-1.5 text-xs"
      >
        <Reply
          class="size-3 shrink-0 text-muted-foreground"
          aria-hidden="true"
        />
        {#if thread}
          <button
            type="button"
            class="truncate font-medium text-foreground/90 underline-offset-2 hover:text-foreground hover:underline"
            title="Open this thread"
            onclick={() => openWorkspaceThread(thread.workspaceId, thread.id)}
          >
            {reportHeading(report)}
          </button>
        {:else}
          <span class="truncate font-medium text-foreground/90"
            >{reportHeading(report)}</span
          >
        {/if}
        <span class={['shrink-0', TONE[standing.tone]]}>· {standing.label}</span
        >
        {#if clock}
          <span class="ml-auto shrink-0 text-muted-foreground">{clock}</span>
        {/if}
      </header>
      <div class="max-h-80 overflow-y-auto px-3 py-2 text-sm text-foreground">
        <ReplyMarkdown
          text={report.body}
          workdir={ctx.workspace?.workdir}
          findPr={ctx.findPr}
          revealFile={ctx.workspace?.revealFile}
        />
      </div>
    </article>
  {/each}
</RowShell>
