<script lang="ts">
  import { splitReply } from '$lib/thread/reply/parse'
  import ReplyBlock from '../reply/ReplyBlock.svelte'
  import StreamingText from '../StreamingText.svelte'
  import type { RowProps } from './context'
  import CopyMessageButton from './CopyMessageButton.svelte'
  import RowShell from './RowShell.svelte'

  let { item, ctx }: RowProps<'reply'> = $props()

  const live = $derived(item.id === ctx.activeIds.reply)
  // Only the tag blocks come out here; the prose is lexed once, as it renders.
  const reply = $derived(splitReply(item.text, { streaming: live }))
  const replyText = $derived(reply.prose)
  // Only the colour and slant change when it becomes one, so the row keeps its height.
  const progress = $derived(ctx.progressIds.has(item.id))
</script>

<RowShell id={item.id} {ctx}>
  <!-- A reply that was only a findings block has nothing to show. -->
  <div class={['group max-w-[42rem]', !reply.shows && 'hidden']}>
    {#if replyText}
      <div
        class={[
          'text-sm',
          progress ? 'agent-progress text-muted-foreground' : 'text-foreground',
        ]}
      >
        <StreamingText
          text={replyText}
          entries={ctx.entries}
          key={item.id}
          {live}
          workdir={ctx.workspace.workdir}
          asOfMs={item.atMs || undefined}
          findPr={ctx.findPr}
          revealFile={ctx.workspace.revealFile}
        />
      </div>
    {/if}
    {#each reply.tagged as segment, index (index)}
      {#if segment.kind === 'tagBlock'}
        <ReplyBlock
          block={segment.block}
          workdir={ctx.workspace.workdir}
          revealFile={ctx.workspace.revealFile}
        />
      {/if}
    {/each}
    <!-- Under the reply, not over it, so it never covers the last words of a line. -->
    <div class="mt-1 flex h-5 items-center">
      <CopyMessageButton
        text={replyText}
        title="Copy message"
        class="text-muted-foreground hover:text-foreground"
      />
    </div>
  </div>
</RowShell>
