<script lang="ts">
  import type { Bar } from './types'

  /** Ranked bars, one a row: the name, a thin bar from a shared baseline, the value at its tip. */
  let {
    bars,
    format,
    label,
    color = 'var(--viz-1)',
  }: {
    bars: Bar[]
    format: (n: number) => string
    label: string
    color?: string
  } = $props()

  const max = $derived(Math.max(...bars.map((bar) => bar.value), 0))
</script>

<ul class="grid gap-2.5" aria-label={label}>
  {#each bars as bar (bar.name)}
    <li
      class="grid grid-cols-[minmax(5rem,8rem)_1fr] items-center gap-3 text-xs"
    >
      <span class="truncate text-muted-foreground" title={bar.name}
        >{bar.name}</span
      >
      <span class="flex min-w-0 items-center gap-2">
        <span
          class="h-2.5 min-w-0.5 rounded-r-[4px] transition-[width] duration-500 ease-out"
          style:width="calc((100% - 3.5rem) * {max > 0 ? bar.value / max : 0})"
          style:background-color={bar.color ?? color}
          aria-hidden="true"
        ></span>
        <span class="font-medium tabular-nums">{format(bar.value)}</span>
      </span>
    </li>
  {/each}
</ul>
