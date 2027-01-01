<!-- The timers and watches that woke the thread: a card each, never the prompt the engine got. -->
<script lang="ts">
  import AlarmClock from '@lucide/svelte/icons/alarm-clock'
  import Eye from '@lucide/svelte/icons/eye'
  import {
    formatThreadTime,
    formatThreadTimeTitle,
  } from '$lib/thread/thread-time'
  import type { TimelineItem } from '$lib/thread/timeline-types'
  import { wakeupHeading, wakeupTone } from '$lib/thread/wakeup'
  import type { RowContext } from './context'
  import RowShell from './RowShell.svelte'

  let {
    item,
    ctx,
  }: { item: Extract<TimelineItem, { kind: 'wakeups' }>; ctx: RowContext } =
    $props()

  const clock = $derived(formatThreadTime(item.atMs))

  const TONE = {
    quiet: 'text-muted-foreground',
    attention: 'text-warning',
  }
</script>

<RowShell id={item.id} {ctx} pop class="flex flex-col gap-2">
  {#each item.wakeups as wakeup (wakeup.id)}
    {@const Icon = wakeup.kind === 'watch' ? Eye : AlarmClock}
    <article
      class="max-w-[42rem] rounded-lg border border-border bg-muted/30"
      data-od-id="thread-wakeup"
      title={formatThreadTimeTitle(item.atMs)}
    >
      <header
        class="flex min-w-0 items-center gap-1.5 border-b border-border px-3 py-1.5 text-xs"
      >
        <Icon
          class="size-3 shrink-0 text-muted-foreground"
          aria-hidden="true"
        />
        <span class={['shrink-0 font-medium', TONE[wakeupTone(wakeup)]]}
          >{wakeupHeading(wakeup)}</span
        >
        {#if wakeup.kind === 'watch'}
          <span class="shrink-0 text-muted-foreground"
            >· {wakeup.checks} {wakeup.checks === 1 ? 'check' : 'checks'}</span
          >
        {/if}
        {#if clock}
          <span class="ml-auto shrink-0 text-muted-foreground">{clock}</span>
        {/if}
      </header>
      <div class="flex flex-col gap-2 px-3 py-2 text-sm text-foreground">
        <p class="whitespace-pre-wrap">{wakeup.note}</p>
        {#if wakeup.command}
          <div class="flex flex-col gap-1 text-xs">
            <code
              class="block truncate rounded bg-muted px-1.5 py-1 font-mono text-muted-foreground"
              title={wakeup.command}>$ {wakeup.command}</code
            >
            {#if wakeup.output}
              <pre
                class="max-h-48 overflow-auto rounded bg-muted/60 px-1.5 py-1 font-mono whitespace-pre-wrap text-muted-foreground">{wakeup.output}</pre>
            {/if}
            {#if wakeup.exit != null}
              <span class="text-muted-foreground">Exit code {wakeup.exit}</span>
            {/if}
          </div>
        {/if}
      </div>
    </article>
  {/each}
</RowShell>
