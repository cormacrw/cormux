<script lang="ts">
  import { windowDrag } from '$lib/primitives/window-drag'
  import { nav } from '$lib/core/nav.svelte'
  import * as Empty from '$lib/components/ui/empty'
  import * as ToggleGroup from '$lib/components/ui/toggle-group'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { readPref, writePref } from '$lib/primitives/local-pref'
  import {
    commands,
    type UsageDashboard,
    type UsageDay,
    type UsageRange,
  } from '$lib/ipc/bindings'
  import ChartColumn from '@lucide/svelte/icons/chart-column'
  import DailyChart from './DailyChart.svelte'
  import SplitBar from './SplitBar.svelte'
  import BarList from './BarList.svelte'
  import {
    RANGES,
    byEffort,
    effortLabel,
    engineLabel,
    foldTail,
    formatCost,
    formatCount,
    formatDuration,
    outcomeLabel,
    toolLabel,
  } from './format'
  import { OUTCOME_COLORS, rampColor, seriesColor } from './palette'
  import type { Part } from './types'

  const RANGE_KEY = 'cormux-usage-range'
  const METRIC_KEY = 'cormux-usage-metric'

  type Metric = 'tokens' | 'turns' | 'cost'
  const METRICS: {
    value: Metric
    label: string
    of: (day: UsageDay) => number
    format: (n: number) => string
  }[] = [
    {
      value: 'tokens',
      label: 'Tokens',
      of: (day) => day.tokens,
      format: formatCount,
    },
    {
      value: 'turns',
      label: 'Turns',
      of: (day) => day.turns,
      format: formatCount,
    },
    {
      value: 'cost',
      label: 'Cost',
      of: (day) => day.costUsd,
      format: (n) => (n >= 100 ? `$${formatCount(n)}` : formatCost(n)),
    },
  ]

  const isRange = (value: unknown): value is UsageRange =>
    RANGES.some((range) => range.value === value)

  const storedRange = readPref(RANGE_KEY)
  let range = $state<UsageRange>(isRange(storedRange) ? storedRange : 'month')
  const storedMetric = readPref(METRIC_KEY)
  let metric = $state<Metric>(
    METRICS.find((m) => m.value === storedMetric)?.value ?? 'tokens',
  )

  let data = $state<UsageDashboard | null>(null)
  let loading = $state(false)
  let title: HTMLHeadingElement | undefined = $state()

  $effect(() => nav.onArrival(() => title?.focus()))

  async function load(which: UsageRange) {
    loading = true
    const result = await commands.usageDashboard(
      which,
      -new Date().getTimezoneOffset(),
    )
    loading = false
    if (which !== range) return
    if (result.status === 'error') toastCoreError(result.error)
    else data = result.data
  }

  $effect(() => {
    void load(range)
  })

  function pickRange(next: string) {
    if (!isRange(next)) return
    range = next
    writePref(RANGE_KEY, next)
  }

  function pickMetric(next: string) {
    const found = METRICS.find((m) => m.value === next)
    if (!found) return
    metric = found.value
    writePref(METRIC_KEY, found.value)
  }

  const chosen = $derived(METRICS.find((m) => m.value === metric)!)
  const rangeLong = $derived(RANGES.find((r) => r.value === range)?.long ?? '')
  const totals = $derived(data?.totals)
  const empty = $derived(data != null && data.totals.turns === 0)

  const perDay = $derived(
    data && data.days.length > 0 ? data.totals.turns / data.days.length : 0,
  )

  /** A split's parts in categorical order, past five folded into Other. */
  function parts(
    slices: UsageDashboard['models'],
    name: (raw: string) => string = (raw) => raw,
  ): Part[] {
    return foldTail(slices, 5).map((slice, i) => ({
      name: slice.name === 'Other' && i === 5 ? 'Other' : name(slice.name),
      value: slice.count,
      color: seriesColor(i, slice.name === 'Other' && i === 5 ? 'Other' : ''),
      darkInk: i === 3,
    }))
  }

  const modelParts = $derived(data ? parts(data.models) : [])
  const engineParts = $derived(data ? parts(data.engines, engineLabel) : [])
  const outcomeParts = $derived<Part[]>(
    data
      ? data.outcomes.map((slice) => ({
          name: outcomeLabel(slice.name),
          value: slice.count,
          color: OUTCOME_COLORS[slice.name] ?? 'var(--viz-other)',
          darkInk: slice.name === 'interrupted',
        }))
      : [],
  )
  const effortBars = $derived.by(() => {
    const ordered = byEffort(data?.efforts ?? [])
    return ordered.map((slice, i) => ({
      name: effortLabel(slice.name),
      value: slice.count,
      color: rampColor(i, ordered.length),
    }))
  })
  const toolBars = $derived(
    (data?.tools ?? []).slice(0, 8).map((slice) => ({
      name: toolLabel(slice.name),
      value: slice.count,
    })),
  )
  const repoBars = $derived(
    (data?.repos ?? []).map((slice) => ({
      name: slice.name,
      value: slice.count,
    })),
  )
  const completedShare = $derived.by(() => {
    if (!data || data.totals.turns === 0) return null
    const done = data.outcomes.find((o) => o.name === 'completed')?.count ?? 0
    return Math.round((done / data.totals.turns) * 100)
  })
</script>

{#snippet tile(label: string, value: string, note: string | null, id: string)}
  <div
    class="glass-card grid content-start gap-1 rounded-xl px-4 py-3.5"
    data-od-id="usage-tile-{id}"
  >
    <span class="text-xs text-muted-foreground">{label}</span>
    <span class="text-[26px] leading-tight font-semibold tracking-tight"
      >{value}</span
    >
    {#if note}
      <span class="truncate text-[11px] text-muted-foreground">{note}</span>
    {/if}
  </div>
{/snippet}

{#snippet card(heading: string, sub: string | null)}
  <header class="mb-4 grid gap-0.5">
    <h2 class="text-sm font-semibold">{heading}</h2>
    {#if sub}<p class="text-xs text-muted-foreground">{sub}</p>{/if}
  </header>
{/snippet}

<section
  class="usage-view flex min-h-0 flex-1 flex-col"
  aria-labelledby="usage-title"
  data-od-id="usage-view"
>
  <header
    class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-border px-6 pt-6 pb-4"
    data-tauri-drag-region
    use:windowDrag
  >
    <div class="grid min-w-0 gap-1">
      <h1
        bind:this={title}
        id="usage-title"
        tabindex="-1"
        class="text-2xl font-semibold tracking-tight outline-none"
      >
        Usage
      </h1>
      <p class="text-xs text-muted-foreground">
        How you've used Cormux on this Mac, {rangeLong}
      </p>
    </div>
    <ToggleGroup.Root
      type="single"
      variant="outline"
      size="sm"
      aria-label="Range"
      class="data-[spacing=0]:rounded-lg"
      data-od-id="usage-range"
      bind:value={() => range, (next) => next && pickRange(next)}
    >
      {#each RANGES as option (option.value)}
        <ToggleGroup.Item value={option.value} class="px-3"
          >{option.label}</ToggleGroup.Item
        >
      {/each}
    </ToggleGroup.Root>
  </header>

  <div class="min-h-0 flex-1 overflow-y-auto">
    {#if !data}
      <p class="p-6 text-sm text-muted-foreground" role="status">
        Loading usage…
      </p>
    {:else if empty}
      <div class="p-6">
        <Empty.Root
          class="border border-dashed border-border/80"
          data-od-id="usage-empty"
        >
          <Empty.Header>
            <Empty.Media variant="icon">
              <ChartColumn aria-hidden="true" />
            </Empty.Media>
            <Empty.Title>
              {range === 'all'
                ? 'Nothing recorded yet'
                : `No turns in ${rangeLong}`}
            </Empty.Title>
            <Empty.Description>
              {range === 'all'
                ? 'Each turn an agent finishes shows up here: its tokens, cost, model and the tools it used.'
                : 'Try a longer range, or start a thread and come back once an agent has finished a turn.'}
            </Empty.Description>
          </Empty.Header>
        </Empty.Root>
      </div>
    {:else if totals}
      <div
        class={[
          'mx-auto grid max-w-6xl gap-4 p-6 transition-opacity duration-(--dur-med)',
          loading && 'opacity-60',
        ]}
        aria-busy={loading}
      >
        <div
          class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6"
          data-od-id="usage-tiles"
        >
          {@render tile(
            'Turns',
            formatCount(totals.turns),
            `${perDay >= 10 ? Math.round(perDay) : perDay.toFixed(1)} a day`,
            'turns',
          )}
          {@render tile(
            'Tokens',
            formatCount(totals.tokens),
            totals.cacheTokens > 0
              ? `+${formatCount(totals.cacheTokens)} cached`
              : null,
            'tokens',
          )}
          {@render tile(
            'Cost',
            formatCost(totals.costUsd),
            totals.turns > 0
              ? `${formatCost(totals.costUsd / totals.turns)} a turn`
              : null,
            'cost',
          )}
          {@render tile(
            'Agent time',
            formatDuration(totals.agentMs),
            completedShare == null ? null : `${completedShare}% completed`,
            'agent-time',
          )}
          {@render tile(
            'Time in Cormux',
            formatDuration(totals.focusedMs),
            'with the window focused',
            'focused',
          )}
          {@render tile(
            'Threads',
            formatCount(totals.threads),
            totals.pullRequests > 0
              ? `${formatCount(totals.pullRequests)} ${totals.pullRequests === 1 ? 'PR' : 'PRs'} opened`
              : null,
            'threads',
          )}
        </div>

        <div class="glass-card rounded-xl p-5" data-od-id="usage-daily">
          <div class="mb-4 flex flex-wrap items-start justify-between gap-3">
            <div class="grid gap-0.5">
              <h2 class="text-sm font-semibold">{chosen.label} per day</h2>
              <p class="text-xs text-muted-foreground">
                {metric === 'tokens'
                  ? 'Input and output, without cache reads and writes'
                  : metric === 'cost'
                    ? 'For engines that report it'
                    : 'Turns agents finished, however they ended'}
              </p>
            </div>
            <ToggleGroup.Root
              type="single"
              size="sm"
              aria-label="Plot"
              class="rounded-lg bg-muted p-0.5"
              bind:value={() => metric, (next) => next && pickMetric(next)}
            >
              {#each METRICS as option (option.value)}
                <ToggleGroup.Item
                  value={option.value}
                  class="h-6 rounded-md! px-2.5 text-xs data-[state=on]:bg-background data-[state=on]:shadow-sm"
                  >{option.label}</ToggleGroup.Item
                >
              {/each}
            </ToggleGroup.Root>
          </div>
          <DailyChart
            days={data.days}
            value={chosen.of}
            format={chosen.format}
            label={chosen.label}
          />
        </div>

        <div class="grid gap-4 lg:grid-cols-2">
          <div class="glass-card rounded-xl p-5" data-od-id="usage-models">
            {@render card('Models', 'Share of turns')}
            <SplitBar parts={modelParts} format={formatCount} label="Models" />
          </div>
          <div class="glass-card rounded-xl p-5" data-od-id="usage-engines">
            {@render card('Engines', 'Share of turns')}
            <SplitBar
              parts={engineParts}
              format={formatCount}
              label="Engines"
            />
            <div class="mt-5 border-t border-border pt-4">
              <h3 class="mb-3 text-xs font-semibold">Effort</h3>
              <BarList bars={effortBars} format={formatCount} label="Effort" />
            </div>
          </div>
        </div>

        <div class="grid gap-4 lg:grid-cols-3">
          <div class="glass-card rounded-xl p-5" data-od-id="usage-tools">
            {@render card('Tool calls', 'By kind')}
            {#if toolBars.length}
              <BarList
                bars={toolBars}
                format={formatCount}
                label="Tool calls"
              />
            {:else}
              <p class="text-xs text-muted-foreground">No tool calls.</p>
            {/if}
          </div>
          <div class="glass-card rounded-xl p-5" data-od-id="usage-outcomes">
            {@render card(
              'Outcomes',
              totals.medianApprovalWaitMs != null
                ? `How turns ended · approvals waited ${formatDuration(totals.medianApprovalWaitMs)} (median)`
                : 'How turns ended',
            )}
            <SplitBar
              parts={outcomeParts}
              format={formatCount}
              label="Outcomes"
            />
          </div>
          <div class="glass-card rounded-xl p-5" data-od-id="usage-repos">
            {@render card('Repos', 'Busiest, by turns')}
            {#if repoBars.length}
              <BarList
                bars={repoBars}
                format={formatCount}
                label="Repos"
                color="var(--viz-3)"
              />
            {:else}
              <p class="text-xs text-muted-foreground">
                Only scratch threads so far.
              </p>
            {/if}
          </div>
        </div>
      </div>
    {/if}
  </div>
</section>

<style>
  /* The chart colours: the validated categorical order, stepped apart for light and dark. */
  .usage-view {
    --viz-1: #257de0;
    --viz-2: #f47230;
    --viz-3: #00b894;
    --viz-4: #f2a600;
    --viz-5: #ee7fac;
    --viz-6: #008a17;
    --viz-other: oklch(0.7 0.01 var(--tint-h));
    --viz-good: #0aac23;
    --viz-warning: #fbb315;
    --viz-serious: #f18a59;
    --viz-critical: #dc3c3d;
    --viz-ramp-1: #84b9f3;
    --viz-ramp-2: #519ced;
    --viz-ramp-3: #257de0;
    --viz-ramp-4: #1b64be;
    --viz-grid: oklch(0 0 0 / 7%);
    --viz-axis: oklch(0 0 0 / 18%);
    --viz-surface: var(--background-solid);
  }

  :global(.dark) .usage-view {
    --viz-1: #338ced;
    --viz-2: #e76624;
    --viz-3: #00a888;
    --viz-4: #d28e05;
    --viz-5: #e24d8b;
    --viz-6: #0aac23;
    --viz-other: oklch(0.5 0.01 var(--tint-h));
    --viz-ramp-1: #1757ac;
    --viz-ramp-2: #2370cd;
    --viz-ramp-3: #338ced;
    --viz-ramp-4: #6aabf1;
    --viz-grid: oklch(1 0 0 / 7%);
    --viz-axis: oklch(1 0 0 / 20%);
  }
</style>
