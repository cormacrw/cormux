<!--
  What the thread's agent is waiting on: its timers and watches, floating over the prompt bar
  like the live status, each with a way to cancel it.
-->
<script lang="ts">
  import AlarmClock from '@lucide/svelte/icons/alarm-clock'
  import Eye from '@lucide/svelte/icons/eye'
  import X from '@lucide/svelte/icons/x'
  import type { ScheduledRow } from '$lib/ipc/bindings'
  import { commands } from '$lib/ipc'
  import { refreshSnapshot } from '$lib/core/sync'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { formatSnoozeUntil } from '$lib/sidebar/snooze'
  import { scheduledLabel } from '$lib/thread/wakeup'

  let { rows }: { rows: ScheduledRow[] } = $props()

  let nowMs = $state(Date.now())
  $effect(() => {
    const timer = setInterval(() => (nowMs = Date.now()), 30_000)
    return () => clearInterval(timer)
  })

  let cancelling = $state<Record<string, boolean>>({})

  async function cancel(id: string) {
    cancelling = { ...cancelling, [id]: true }
    const result = await commands.cancelScheduled(id)
    if (result.status === 'error') {
      toastCoreError(result.error, "Couldn't cancel it")
      cancelling = { ...cancelling, [id]: false }
    }
    await refreshSnapshot()
  }

  function detail(row: ScheduledRow) {
    if (row.kind === 'timer') return null
    const parts = [`$ ${row.command ?? ''}`]
    if (row.lastCheckedAtMs != null) {
      const exit =
        row.lastExit == null ? 'no exit code' : `exit ${row.lastExit}`
      parts.push(
        `Last checked ${formatSnoozeUntil(row.lastCheckedAtMs, nowMs)} (${exit}), ${row.checks} so far`,
      )
    }
    if (row.expiresAtMs != null) {
      parts.push(`Gives up ${formatSnoozeUntil(row.expiresAtMs, nowMs)}`)
    }
    return parts.join('\n')
  }
</script>

<ul
  class="glass-pane pointer-events-auto max-w-full min-w-0 space-y-1 rounded-[14px] py-1.5 pr-1.5 pl-3 text-xs shadow-none"
  data-od-id="scheduled-strip"
  aria-label="Waiting on"
>
  {#each rows as row (row.id)}
    {@const Icon = row.kind === 'watch' ? Eye : AlarmClock}
    <li
      class="flex min-w-0 items-center gap-1.5"
      data-od-id="scheduled-row"
      title={detail(row)}
    >
      <Icon
        class={[
          'size-3 shrink-0 text-primary-ink',
          row.kind === 'watch' && !row.fired && 'animate-pulse',
        ]}
        aria-hidden="true"
      />
      <span class="shrink-0 font-medium text-foreground/85"
        >{scheduledLabel(row, nowMs)}</span
      >
      <span class="truncate text-muted-foreground">· {row.note}</span>
      <button
        type="button"
        class="ml-auto grid size-5 shrink-0 place-items-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-50"
        aria-label="Cancel {row.kind === 'watch'
          ? 'watch'
          : 'timer'}: {row.note}"
        title="Cancel"
        data-od-id="scheduled-cancel"
        disabled={cancelling[row.id]}
        onclick={() => void cancel(row.id)}
      >
        <X class="size-3" aria-hidden="true" />
      </button>
    </li>
  {/each}
</ul>
