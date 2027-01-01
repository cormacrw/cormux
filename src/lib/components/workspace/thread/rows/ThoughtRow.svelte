<script lang="ts">
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import ReplyMarkdown from '../reply/ReplyMarkdown.svelte'
  import type { RowProps } from './context'
  import Fold from './Fold.svelte'
  import RowShell from './RowShell.svelte'

  let { item, ctx }: RowProps<'thought'> = $props()
</script>

<RowShell id={item.id} {ctx}>
  <Fold
    id={item.id}
    {ctx}
    class="group/thought max-w-[42rem]"
    summaryClass="inline-flex cursor-pointer list-none items-center gap-1 text-xs text-muted-foreground select-none hover:text-foreground [&::-webkit-details-marker]:hidden"
  >
    {#snippet summary()}
      <ChevronRight
        class="size-3 transition-transform group-open/thought:rotate-90"
        aria-hidden="true"
      />
      {#if item.id === ctx.activeIds.thought}
        <span class="animate-pulse">Thinking…</span>
      {:else}
        Thought
      {/if}
    {/snippet}
    <div
      class="mt-1 border-l-2 border-border pl-3 text-sm text-muted-foreground"
    >
      <!-- No cursor: a thought shows Thinking… above it instead. -->
      <ReplyMarkdown
        text={item.text}
        streaming={item.id === ctx.activeIds.thought}
        cursor={false}
        workdir={ctx.workspace.workdir}
        asOfMs={item.atMs || undefined}
        findPr={ctx.findPr}
        revealFile={ctx.workspace.revealFile}
      />
    </div>
  </Fold>
</RowShell>
