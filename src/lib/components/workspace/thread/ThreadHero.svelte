<!--
  An empty conversation: a big greeting just above the prompt bar instead of
  the last conversation's messages, with a card to resume an earlier
  conversation. Under the greeting: the agent, and the branch and workspace it
  works in. As wide as the prompt bar, so the two line up. Its box runs down to
  the bar's top edge, so sending the first prompt drops it out of view right
  behind the bar.
-->
<script lang="ts" module>
  import type { ThreadView } from '$lib/thread/thread-view'

  /** The column a greeting stands in, from the top of the page down to the prompt bar. */
  export const HERO_COLUMN =
    'mx-auto flex min-h-full w-full max-w-(--thread-column) flex-col overflow-clip px-4 pt-3 select-text'

  /**
   * A loaded conversation with nothing in it shows the greeting instead, unless the agent
   * is at work in it (or paused mid-turn): asking what to build then would be wrong, and the
   * live status above the prompt bar needs the conversation's room beneath it.
   */
  export function showsHero(view: ThreadView) {
    return view.loaded && view.items.length === 0 && view.live === null
  }
</script>

<script lang="ts">
  import { plural } from '$lib/format/plural'
  import * as Select from '$lib/components/ui/select'
  import { formatRelativeAge } from '$lib/format/relative-time'
  import type { ConversationSummary } from '$lib/ipc/bindings'
  import { heroLine } from '$lib/thread/conversations'
  import GitBranch from '@lucide/svelte/icons/git-branch'
  import History from '@lucide/svelte/icons/history'
  import {
    conversationPart,
    greetingPart,
  } from '$lib/thread/conversation-motion'

  let {
    greeting,
    who,
    earlier = [],
    nowMs = 0,
    onResume,
  }: {
    /** Picks the greeting; the same one for as long as the conversation stays empty. */
    greeting: string
    /** The agent and where it works; none on the new thread page, until it's sent. */
    who?: { role: string; branch: string; workspace: string }
    earlier?: ConversationSummary[]
    nowMs?: number
    onResume?: (conversation: ConversationSummary) => Promise<void>
  } = $props()

  const line = $derived(heroLine(greeting))
  const part = conversationPart()

  let resuming = $state(false)

  function title(conversation: ConversationSummary) {
    return conversation.firstPrompt ?? 'Untitled conversation'
  }

  function meta(conversation: ConversationSummary) {
    const count = plural(conversation.prompts, 'message')
    return `${formatRelativeAge(conversation.lastAtMs, nowMs)} · ${count}`
  }

  // Picking one resumes it straight away, like picking a task types its prompt.
  async function resume(id: string) {
    const conversation = earlier.find((row) => row.id === id)
    if (!conversation || resuming || !onResume) return
    resuming = true
    try {
      await onResume(conversation)
    } finally {
      resuming = false
    }
  }
</script>

<div
  use:part
  use:greetingPart
  class="thread-hero mt-auto -mb-2 flex w-[min(var(--thread-column),calc(100cqw-8px))] flex-col gap-5 self-center pt-10 pb-10"
  data-od-id="thread-hero"
>
  <h2
    class="text-4xl font-semibold tracking-tight text-balance text-foreground sm:text-5xl"
  >
    {line}
  </h2>

  {#if who}
    <p
      class="hero-who -mt-2 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted-foreground"
      data-od-id="thread-hero-who"
    >
      <span class="font-medium text-foreground">{who.role}</span>
      <span aria-hidden="true">·</span>
      <span class="flex min-w-0 items-center gap-1 font-mono text-xs">
        <GitBranch class="size-3.5 shrink-0" aria-hidden="true" />
        <span class="truncate">{who.branch}</span>
      </span>
      <span aria-hidden="true">·</span>
      <span class="truncate">{who.workspace}</span>
    </p>
  {/if}

  {#if earlier.length}
    <div class="grid gap-3 sm:grid-cols-2">
      <section
        class="glass-card flex flex-col gap-2 rounded-[16px] p-3"
        aria-labelledby="resume-title"
        data-od-id="resume-card"
      >
        <h3
          id="resume-title"
          class="flex items-center gap-1.5 px-2.5 text-xs font-medium text-muted-foreground"
        >
          <History class="size-3.5" aria-hidden="true" />
          Resume a conversation
        </h3>
        <Select.Root
          type="single"
          value=""
          onValueChange={(next) => void resume(next)}
        >
          <Select.Trigger
            class="w-full"
            aria-label="Earlier conversation"
            disabled={resuming}
            data-od-id="resume-select"
          >
            <span class="truncate text-muted-foreground"
              >Pick a conversation…</span
            >
          </Select.Trigger>
          <Select.Content align="start" class="max-w-[min(400px,100vw-2rem)]">
            {#each earlier as conversation (conversation.id)}
              <Select.Item
                value={conversation.id}
                label={title(conversation)}
                class="rounded-lg py-2 pl-2.5"
              >
                <span class="flex min-w-0 flex-col gap-0.5">
                  <span class="truncate">{title(conversation)}</span>
                  <span class="truncate text-xs text-muted-foreground"
                    >{meta(conversation)}</span
                  >
                </span>
              </Select.Item>
            {/each}
          </Select.Content>
        </Select.Root>
      </section>
    </div>
  {/if}
</div>

<style>
  /* Sending the first prompt: it falls out of view (the transition is in app.css). */
  .thread-hero {
    view-transition-name: thread-hero;
  }

  .thread-hero h2,
  .hero-who,
  .thread-hero section {
    animation: hero-in var(--dur-slide) var(--ease-out-snappy) backwards;
  }

  .hero-who {
    animation-delay: 40ms;
  }

  .thread-hero section {
    animation-delay: 90ms;
  }

  @keyframes hero-in {
    from {
      opacity: 0;
      transform: translate3d(0, 10px, 0);
    }
  }
</style>
