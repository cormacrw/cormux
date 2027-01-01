<script lang="ts">
  import ChartTooltip from './ChartTooltip.svelte'
  import { formatShare } from './format'

  import type { Part } from './types'

  /** One whole split into its parts: a tall segmented bar, then a legend with each part's share. */
  let {
    parts,
    format,
    label,
  }: {
    parts: Part[]
    format: (n: number) => string
    /** What the whole is, for the bar's accessible name. */
    label: string
  } = $props()

  const GAP = 2

  let width = $state(0)
  let hover = $state<number | null>(null)

  const shown = $derived(parts.filter((part) => part.value > 0))
  const total = $derived(shown.reduce((sum, part) => sum + part.value, 0))
  const blocks = $derived.by(() => {
    const room = Math.max(0, width - GAP * (shown.length - 1))
    let at = 0
    return shown.map((part) => {
      const w = total > 0 ? (part.value / total) * room : 0
      const block = { ...part, x: at, w, share: formatShare(part.value, total) }
      at += w + GAP
      return block
    })
  })
  const description = $derived(
    shown
      .map((part) => `${part.name} ${formatShare(part.value, total)}`)
      .join(', '),
  )
</script>

<div class="grid gap-3">
  <div
    class="relative h-7"
    bind:clientWidth={width}
    role="img"
    aria-label="{label}: {description}"
  >
    {#each blocks as block, i (block.name)}
      <div
        class="absolute inset-y-0 flex items-center overflow-visible rounded-[4px] px-2 transition-[filter] duration-(--dur-fast)"
        class:brightness-110={hover === i}
        style:left="{block.x}px"
        style:width="{Math.max(block.w, 2)}px"
        style:background-color={block.color}
        onpointerenter={() => (hover = i)}
        onpointerleave={() => (hover = null)}
        aria-hidden="true"
      >
        {#if block.w > block.share.length * 7 + 14}
          <span
            class={[
              'text-[11px] font-semibold tabular-nums',
              block.darkInk ? 'text-[#0b0b0b]' : 'text-white',
            ]}>{block.share}</span
          >
        {/if}
      </div>
    {/each}
    {#if hover != null && blocks[hover]}
      {@const block = blocks[hover]!}
      <ChartTooltip x={block.x + block.w / 2} y={0} {width}>
        <div class="text-sm font-semibold tabular-nums">
          {format(block.value)}
          <span class="font-normal text-muted-foreground">{block.share}</span>
        </div>
        <div class="text-muted-foreground">{block.name}</div>
      </ChartTooltip>
    {/if}
  </div>

  <ul class="grid gap-1.5 text-xs">
    {#each blocks as block, i (block.name)}
      <li
        class="flex items-center gap-2"
        onpointerenter={() => (hover = i)}
        onpointerleave={() => (hover = null)}
      >
        <span
          class="size-2.5 shrink-0 rounded-[3px]"
          style:background-color={block.color}
          aria-hidden="true"
        ></span>
        <span class="min-w-0 flex-1 truncate">{block.name}</span>
        <span class="text-muted-foreground tabular-nums"
          >{format(block.value)}</span
        >
        <span class="w-9 text-right font-medium tabular-nums"
          >{block.share}</span
        >
      </li>
    {/each}
  </ul>
</div>
