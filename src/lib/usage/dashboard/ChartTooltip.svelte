<script lang="ts">
  import type { Snippet } from 'svelte'

  /** Where to point, in the chart's own pixels; the tip sits above and flips in from the edges. */
  let {
    x,
    y,
    width,
    children,
  }: { x: number; y: number; width: number; children: Snippet } = $props()

  let tipWidth = $state(0)
  const left = $derived(
    Math.max(0, Math.min(x - tipWidth / 2, width - tipWidth)),
  )
</script>

<div
  class="glass-pop pointer-events-none absolute z-10 min-w-28 rounded-lg border border-border bg-popover px-2.5 py-1.5 text-xs text-popover-foreground shadow-lg"
  style:left="{left}px"
  style:top="{y}px"
  style:transform="translateY(calc(-100% - 10px))"
  bind:clientWidth={tipWidth}
  role="tooltip"
>
  {@render children()}
</div>
