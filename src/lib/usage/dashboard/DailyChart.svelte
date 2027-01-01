<script lang="ts">
  import type { UsageDay } from '$lib/ipc/bindings'
  import { formatAxisDay, formatDay, niceTicks } from './format'
  import ChartTooltip from './ChartTooltip.svelte'

  let {
    days,
    value,
    format,
    label,
  }: {
    days: UsageDay[]
    value: (day: UsageDay) => number
    format: (n: number) => string
    /** What's plotted, for the tooltip and the table. */
    label: string
  } = $props()

  const HEIGHT = 220
  const M = { top: 12, right: 12, bottom: 26, left: 48 }

  let width = $state(0)
  let hover = $state<number | null>(null)

  const plotW = $derived(Math.max(0, width - M.left - M.right))
  const plotH = HEIGHT - M.top - M.bottom
  const values = $derived(days.map(value))
  const ticks = $derived(niceTicks(Math.max(...values, 0)))
  const yMax = $derived(ticks[ticks.length - 1] || 1)

  const x = (i: number) =>
    M.left + (days.length <= 1 ? plotW / 2 : (i / (days.length - 1)) * plotW)
  const y = (v: number) => M.top + plotH - (v / yMax) * plotH

  // A smooth curve that never overshoots: monotone cubic through the points.
  function curve(points: [number, number][]): string {
    if (points.length === 0) return ''
    if (points.length === 1) return `M${points[0]![0]},${points[0]![1]}`
    const n = points.length
    const dx = points.slice(1).map(([px], i) => px - points[i]![0])
    const slope = points
      .slice(1)
      .map(([, py], i) => (py - points[i]![1]) / (dx[i] || 1))
    const tangent = points.map((_, i) => {
      if (i === 0) return slope[0]!
      if (i === n - 1) return slope[n - 2]!
      const a = slope[i - 1]!
      const b = slope[i]!
      const h0 = dx[i - 1]!
      const h1 = dx[i]!
      const p = (a * h1 + b * h0) / (h0 + h1)
      return (
        (Math.sign(a) + Math.sign(b)) *
          Math.min(Math.abs(a), Math.abs(b), 0.5 * Math.abs(p)) || 0
      )
    })
    let d = `M${points[0]![0]},${points[0]![1]}`
    for (let i = 0; i < n - 1; i++) {
      const [x0, y0] = points[i]!
      const [x1, y1] = points[i + 1]!
      const h = dx[i]! / 3
      d += `C${x0 + h},${y0 + tangent[i]! * h} ${x1 - h},${y1 - tangent[i + 1]! * h} ${x1},${y1}`
    }
    return d
  }

  const points = $derived(
    values.map((v, i) => [x(i), y(v)] as [number, number]),
  )
  const line = $derived(curve(points))
  const area = $derived(
    points.length
      ? `${line}L${points[points.length - 1]![0]},${y(0)}L${points[0]![0]},${y(0)}Z`
      : '',
  )

  /** About six dates along the bottom, always the first and last. */
  const xTicks = $derived.by(() => {
    if (days.length === 0) return []
    const room = Math.max(2, Math.floor(plotW / 72))
    const step = Math.max(1, Math.ceil((days.length - 1) / (room - 1)))
    const out: number[] = []
    for (let i = days.length - 1; i >= 0; i -= step) out.unshift(i)
    if (out[0] !== 0 && out[0]! * (plotW / days.length) > 40) out.unshift(0)
    else if (out[0] !== 0) out[0] = 0
    return out
  })

  function pick(event: PointerEvent) {
    const rect = (event.currentTarget as SVGElement).getBoundingClientRect()
    const px = event.clientX - rect.left - M.left
    const i = Math.round((px / (plotW || 1)) * (days.length - 1))
    hover = Math.max(0, Math.min(days.length - 1, i))
  }

  function keydown(event: KeyboardEvent) {
    const last = days.length - 1
    const at = hover ?? last
    const next =
      event.key === 'ArrowLeft'
        ? at - 1
        : event.key === 'ArrowRight'
          ? at + 1
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? last
              : null
    if (next == null) return
    event.preventDefault()
    hover = Math.max(0, Math.min(last, next))
  }

  const valueText = $derived.by(() => {
    const at = hover ?? days.length - 1
    const day = days[at]
    return day ? `${formatDay(day.dayMs)}: ${format(values[at] ?? 0)}` : ''
  })

  const peak = $derived(
    values.reduce((best, v, i) => (v > (values[best] ?? 0) ? i : best), 0),
  )
</script>

<div class="relative" bind:clientWidth={width}>
  {#if width > 0}
    <svg
      {width}
      height={HEIGHT}
      class="block overflow-visible rounded-md outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
      role="slider"
      aria-label="{label} per day"
      aria-valuemin={0}
      aria-valuemax={Math.max(0, days.length - 1)}
      aria-valuenow={hover ?? days.length - 1}
      aria-valuetext={valueText}
      tabindex="0"
      onpointermove={pick}
      onpointerleave={() => (hover = null)}
      onfocus={() => (hover ??= days.length - 1)}
      onblur={() => (hover = null)}
      onkeydown={keydown}
    >
      <defs>
        <linearGradient id="usage-area-fill" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0%" stop-color="var(--viz-1)" stop-opacity="0.28" />
          <stop offset="100%" stop-color="var(--viz-1)" stop-opacity="0.02" />
        </linearGradient>
      </defs>

      {#each ticks as tick (tick)}
        <line
          x1={M.left}
          x2={M.left + plotW}
          y1={y(tick)}
          y2={y(tick)}
          class={tick === 0 ? 'stroke-(--viz-axis)' : 'stroke-(--viz-grid)'}
          stroke-width="1"
          shape-rendering="crispEdges"
        />
        <text
          x={M.left - 8}
          y={y(tick)}
          dy="0.32em"
          text-anchor="end"
          class="fill-muted-foreground text-[10px] tabular-nums"
          >{format(tick)}</text
        >
      {/each}

      {#each xTicks as i (i)}
        <text
          x={x(i)}
          y={HEIGHT - 6}
          text-anchor={i === 0
            ? 'start'
            : i === days.length - 1
              ? 'end'
              : 'middle'}
          class="fill-muted-foreground text-[10px] tabular-nums"
          >{formatAxisDay(days[i]!.dayMs)}</text
        >
      {/each}

      <path d={area} fill="url(#usage-area-fill)" />
      <path
        d={line}
        fill="none"
        stroke="var(--viz-1)"
        stroke-width="2"
        stroke-linejoin="round"
        stroke-linecap="round"
      />

      {#if values[peak]! > 0 && hover == null}
        <circle
          cx={x(peak)}
          cy={y(values[peak]!)}
          r="4"
          fill="var(--viz-1)"
          class="stroke-(--viz-surface)"
          stroke-width="2"
        />
        <text
          x={x(peak)}
          y={y(values[peak]!) - 10}
          text-anchor={peak === 0
            ? 'start'
            : peak === days.length - 1
              ? 'end'
              : 'middle'}
          class="fill-foreground text-[11px] font-medium tabular-nums"
          >{format(values[peak]!)}</text
        >
      {/if}

      {#if hover != null}
        <line
          x1={x(hover)}
          x2={x(hover)}
          y1={M.top}
          y2={y(0)}
          class="stroke-(--viz-axis)"
          stroke-width="1"
        />
        <circle
          cx={x(hover)}
          cy={y(values[hover]!)}
          r="4.5"
          fill="var(--viz-1)"
          class="stroke-(--viz-surface)"
          stroke-width="2"
        />
      {/if}
    </svg>

    {#if hover != null}
      <ChartTooltip x={x(hover)} y={y(values[hover]!)} {width}>
        <div class="text-sm font-semibold tabular-nums">
          {format(values[hover]!)}
        </div>
        <div class="flex items-center gap-1.5 text-muted-foreground">
          <span class="h-0.5 w-2.5 rounded-full bg-(--viz-1)"></span>
          {label} · {formatDay(days[hover]!.dayMs)}
        </div>
      </ChartTooltip>
    {/if}
  {/if}

  <table class="sr-only">
    <caption>{label} per day</caption>
    <thead><tr><th>Day</th><th>{label}</th></tr></thead>
    <tbody>
      {#each days as day, i (day.dayMs)}
        <tr><td>{formatDay(day.dayMs)}</td><td>{format(values[i]!)}</td></tr>
      {/each}
    </tbody>
  </table>
</div>
