<script lang="ts">
  import {
    sendToThread,
    stopThread,
    switchConversation,
  } from '$lib/thread/actions'
  import { commands } from '$lib/ipc'
  import { plural, pluralWord } from '$lib/format/plural'
  import { onDestroy } from 'svelte'
  import { startsOver } from '$lib/core/owner-scoped'
  import { Button } from '$lib/components/ui/button'
  import { entities, prs, threads, workspaces, workspaceUi } from '$lib/state'
  import { threadLinks } from '$lib/thread/thread-links'
  import { workspaceDiff } from '$lib/changes/diff-store.svelte'
  import { threadTimeline } from '$lib/thread/timeline-store.svelte'
  import { sidebarWorkspaces } from '$lib/sidebar/thread-list-store.svelte'
  import { openWorkspace, revealFileInWorkspace } from '$lib/nav/open'
  import { scene } from '$lib/background/scene.svelte'
  import type { Thread } from '$lib/state/threads.svelte'
  import type { Workspace } from '$lib/state/workspaces.svelte'
  import Pause from '@lucide/svelte/icons/pause'
  import Bot from '@lucide/svelte/icons/bot'
  import AgentSpinner from './AgentSpinner.svelte'
  import ThreadComposer, { type ComposerTarget } from './ThreadComposer.svelte'
  import ThreadComposerTools from './ThreadComposerTools.svelte'
  import ThreadOptionPicker, {
    threadOptions,
  } from './ThreadOptionPicker.svelte'
  import ThreadConversation from './ThreadConversation.svelte'
  import ThreadHero, { showsHero } from './ThreadHero.svelte'
  import ThreadIntro from './ThreadIntro.svelte'
  import ThreadReferences from './ThreadReferences.svelte'
  import ScheduledStrip from './ScheduledStrip.svelte'
  import type { ConversationSource } from './rows/context'
  import type { ConversationSummary } from '$lib/ipc/bindings'

  let {
    workspace,
    thread,
  }: {
    workspace: Workspace
    thread: Thread
  } = $props()

  const threadId = $derived(thread.id)

  const diffFileByPath = $derived(
    new Map(
      (workspaceDiff.filesByWorkspace[workspace.id] ?? []).map((file) => [
        file.path,
        file,
      ]),
    ),
  )
  const source: ConversationSource = {
    findPr: (repoFullName, num) => prs.find(repoFullName, num),
    workspace: {
      get id() {
        return workspace.id
      },
      get workdir() {
        return workspace.worktreePath
      },
      diffFile: (path) => diffFileByPath.get(path),
      revealFile: (path, line = null) =>
        revealFileInWorkspace(workspace.id, threadId, path, line),
    },
  }
  const view = $derived(threadTimeline.threadView(threadId))
  const shown = $derived(workspaceUi.activeTab === 'thread')
  const live = $derived(view.live)
  // Only the workspace's own thread has an agent that can set them.
  const scheduled = $derived(
    workspace.ownThreadId === threadId ? workspace.scheduled : [],
  )
  const floating = $derived(live != null || scheduled.length > 0)
  const showHero = $derived(showsHero(view))
  let conversation: ThreadConversation | undefined = $state()

  // The model the thread is on, named over the agent's turns; read again after a pick.
  let model = $state('')
  function readModel(id: string) {
    void commands.threadModels(id).then((result) => {
      if (id !== threadId || result.status !== 'ok') return
      const { current, options } = result.data
      model = options.find((option) => option.id === current)?.label ?? ''
    })
  }
  $effect(() => {
    model = ''
    readModel(threadId)
  })
  const modelSource = $derived.by(() => {
    const picked = threadOptions('model', threadId)
    return {
      ...picked,
      set: async (next: string | null) => {
        const failed = await picked.set(next)
        if (!failed) readModel(picked.key)
        return failed
      },
    }
  })

  const threadEntities = $derived(entities.forThread(thread.id))
  // Threads tied to this one are always listed: the panel is the only place they show.
  const linkedThreads = $derived(
    threadLinks(thread, {
      thread: (id) => threads.getById(id),
      startedBy: (id) => threads.startedBy(id),
      workspace: (id) => workspaces.getById(id),
    }),
  )
  const hasReferences = $derived(
    linkedThreads.length > 0 || threadEntities.length > 0,
  )

  const listSkills = $derived.by(() => {
    const id = threadId
    return () => commands.listThreadSkills(id)
  })
  const composer: ComposerTarget = $derived({
    draftKey: threadId,
    inputLabel: 'Message the agent',
    sendLabel: 'Send to agent',
    placeholder: 'Message the agent…',
    disabled: false,
    send: async (text, modEnter, attachments, interrupt) => {
      const sent = await sendToThread(threadId, text, attachments, interrupt)
      // ⌘↵: on to the next thread that needs you, if there is one.
      const next =
        sent && modEnter && sidebarWorkspaces.nextAfterSend(workspace.id)
      if (next) openWorkspace(next.id)
      return sent
    },
    listSkills,
    // Read when ↑ recalls a prompt. Read here, it rebuilt the composer and walked the whole
    // thread for prompts on every streamed chunk.
    get promptHistory() {
      return view.promptHistory
    },
    stop: thread.status === 'running' ? () => void stopThread(threadId) : null,
    pickers: composerPickers,
    tools: composerTools,
  })

  const AGENTS_SHOWN = 4
  // The live status floats over the end of the timeline, which leaves room for all of it.
  let liveStatusHeight = $state(0)

  $effect(() => {
    if (view.loaded) scene.showConversation(!showHero)
  })

  // The greeting offers the earlier conversations the core lists. A resumed conversation can
  // start further back than what's loaded, so it reads back to where it starts.
  let earlier = $derived<ConversationSummary[]>(startsOver(threadId, []))
  $effect(() => {
    if (!showHero) return
    // Read again for each conversation the greeting stands in for.
    void view.conversation.id
    let stale = false
    void threadTimeline.earlierConversations(threadId).then((found) => {
      if (!stale) earlier = found
    })
    return () => {
      stale = true
    }
  })

  onDestroy(() => scene.reset())
</script>

<div
  id="thread-panel"
  data-od-id="thread-panel"
  class="relative flex min-h-0 flex-1 flex-col"
  data-references={hasReferences}
>
  <ThreadConversation
    bind:this={conversation}
    {threadId}
    {model}
    {source}
    {shown}
    contentClass={['pt-3', floating ? 'pb-14' : 'pb-4']}
    padBottom={floating && liveStatusHeight
      ? `calc(${liveStatusHeight}px + 1.75rem)`
      : undefined}
  >
    {#snippet aside()}
      {#if hasReferences}
        <!-- Docks in the gutter beside the conversation, above the prompt bar. -->
        <div class="references-dock">
          {#if threadEntities.length}
            <ThreadReferences
              heading="References"
              odId="thread-references"
              entities={threadEntities}
            />
          {/if}
          {#if linkedThreads.length}
            <ThreadReferences
              heading="Related threads"
              odId="thread-related"
              threads={linkedThreads}
            />
          {/if}
        </div>
      {/if}
    {/snippet}
    {#snippet hero(nowMs: number)}
      <ThreadHero
        greeting="{threadId}:{view.conversation.id}"
        who={{
          branch: workspace.branch,
          workspace: workspace.name,
        }}
        {earlier}
        {nowMs}
        onResume={(to) => switchConversation(threadId, to)}
      />
    {/snippet}
    {#snippet intro()}
      <ThreadIntro {thread} {workspace} />
    {/snippet}
  </ThreadConversation>

  {#snippet liveStatus()}
    {@const agents = live?.agents ?? []}
    <div
      class="flex max-w-full min-w-0 flex-col items-start gap-1"
      bind:clientHeight={liveStatusHeight}
    >
      {#if scheduled.length}
        <div class="live-status max-w-full min-w-0">
          <ScheduledStrip rows={scheduled} />
        </div>
      {/if}
      {#if agents.length}
        <ul
          class="live-status glass-pane max-w-full min-w-0 space-y-1 rounded-[14px] py-1.5 pr-3.5 pl-3 text-xs shadow-none"
          data-od-id="running-agents"
          aria-label="Running agents"
        >
          {#each agents.slice(0, AGENTS_SHOWN) as agent (agent.id)}
            <li class="flex min-w-0 items-center gap-1.5">
              <Bot
                class="size-3 shrink-0 animate-pulse text-primary-ink"
                aria-hidden="true"
              />
              <span class="shrink-0 font-medium text-foreground/85"
                >{agent.description}</span
              >
              {#if agent.latest}
                <span
                  class="truncate text-muted-foreground"
                  title={agent.latest}>· {agent.latest}</span
                >
              {/if}
              {#if agent.steps}
                <span class="shrink-0 text-muted-foreground/70"
                  >· {plural(agent.steps, 'step')}</span
                >
              {/if}
            </li>
          {/each}
          {#if agents.length > AGENTS_SHOWN}
            <li class="pl-[1.125rem] text-muted-foreground">
              +{agents.length - AGENTS_SHOWN} more
            </li>
          {/if}
        </ul>
      {/if}
      {#if live}
        <div
          class="live-status glass-pane flex max-w-full min-w-0 items-center gap-2 rounded-full py-1.5 pr-3.5 pl-3 text-xs shadow-none"
          data-od-id="live-status"
        >
          {#if live?.paused}
            <Pause
              class="size-3 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
          {:else}
            <AgentSpinner class="mr-1" />
          {/if}
          <span
            class={[
              'shrink-0 font-medium text-foreground/85',
              // Re-added on resume as the spinner remounts, so both restart the beat together.
              !live?.paused && 'agent-working-text',
            ]}>{live?.title}</span
          >
          {#if live?.subtitle && live.subtitle !== live.title}
            <span class="truncate text-muted-foreground">· {live.subtitle}</span
            >
          {/if}
          {#if agents.length}
            <span class="shrink-0 text-muted-foreground"
              >· {agents.length}
              {pluralWord(agents.length, 'agent')} running</span
            >
          {/if}
        </div>
      {/if}
    </div>
  {/snippet}

  {#if thread.retired}
    <div class="px-1 pt-2 pb-4">
      <p
        class="glass-pane mx-auto flex max-w-(--thread-column) items-center justify-between gap-3 rounded-[18px] px-4 py-3 text-sm text-muted-foreground"
        data-od-id="thread-read-only"
      >
        This earlier thread is read-only.
        <Button
          variant="secondary"
          size="sm"
          onclick={() => openWorkspace(workspace.id)}
        >
          Go to the current thread
        </Button>
      </p>
    </div>
  {:else}
    <ThreadComposer
      target={composer}
      {shown}
      status={floating ? liveStatus : undefined}
      onSent={() => conversation?.followEnd()}
    />
  {/if}
</div>

{#snippet composerPickers()}
  <ThreadOptionPicker kind="model" source={modelSource} />
  <ThreadOptionPicker
    kind="effort"
    source={threadOptions('effort', threadId)}
  />
{/snippet}
{#snippet composerTools()}
  <ThreadComposerTools {thread} />
{/snippet}

<style>
  #thread-panel {
    container: thread / inline-size;
  }

  /* Hidden until the pane is wide enough to hold it beside a readable conversation. */
  .references-dock {
    display: none;
    position: absolute;
    top: 0.75rem;
    right: 1.25rem;
    bottom: 0.75rem;
    z-index: 5;
    width: 248px;
    flex-direction: column;
    gap: 0.5rem;
    pointer-events: none;
  }

  .references-dock > :global(*) {
    pointer-events: auto;
  }

  @container thread (min-width: 900px) {
    .references-dock {
      display: flex;
    }
  }

  /* Short of a gutter that fits it, the conversation and prompt bar move over to make room. */
  @container thread (min-width: 900px) and (max-width: 1319px) {
    [data-references='true'] > :global(*) {
      --references-gutter: 280px;
    }
  }

  /* Floats in a beat after a send, once a first prompt's greeting has fallen away. */
  .live-status {
    animation: live-status-in var(--dur-med) var(--ease-out-snappy) 400ms
      backwards;
  }

  @keyframes live-status-in {
    from {
      opacity: 0;
      transform: translate3d(0, 6px, 0);
    }
  }
</style>
