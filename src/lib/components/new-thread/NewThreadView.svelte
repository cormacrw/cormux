<!--
  The first page: what a brand new thread looks like. There's no workspace behind it yet;
  sending the first message spawns one, in its own worktree, and opens it.
-->
<script lang="ts">
  import { openWorkspace } from '$lib/nav/open'
  import { openSettings } from '$lib/settings/open'
  import { windowDrag } from '$lib/primitives/window-drag'
  import { onMount, untrack } from 'svelte'
  import { Button } from '$lib/components/ui/button'
  import * as Select from '$lib/components/ui/select'
  import ThreadComposer, {
    type ComposerTarget,
  } from '$lib/components/workspace/thread/ThreadComposer.svelte'
  import ThreadHero, {
    HERO_COLUMN,
  } from '$lib/components/workspace/thread/ThreadHero.svelte'
  import EnginePicker from '$lib/components/new-thread/EnginePicker.svelte'
  import ThreadOptionPicker, {
    draftOptions,
  } from '$lib/components/workspace/thread/ThreadOptionPicker.svelte'
  import type { ComposerAttachment } from '$lib/composer/attachments'
  import { commands } from '$lib/ipc'
  import type { EngineKind } from '$lib/ipc/bindings'
  import { focusPrompt, focusPromptAfterPicker } from '$lib/keyboard/focus-home'
  import { shellDialogs } from '$lib/state/shell-dialogs.svelte'
  import { shortcutLabel } from '$lib/keyboard/shortcuts'
  import { keyboardLayers } from '$lib/keyboard/layers.svelte'
  import { resolveDefaultRepoId } from '$lib/settings/default-repo'
  import { repos } from '$lib/state'
  import { scene } from '$lib/background/scene.svelte'
  import { nav } from '$lib/core/nav.svelte'
  import { settings } from '$lib/settings/store.svelte'
  import {
    enterConversation,
    firstPromptTransition,
  } from '$lib/thread/conversation-motion'
  import { startThread } from '$lib/workspace/start-thread'
  import { freshHeroSeed } from '$lib/thread/conversations'
  import Folder from '@lucide/svelte/icons/folder'

  let repoId = $state('')
  let repoOpen = $state(false)
  let repoTrigger = $state<HTMLButtonElement | null>(null)
  /** The engine picked for this thread; until one is, it's the default from Settings. */
  let pickedEngine = $state<EngineKind | null>(null)
  /** The engines installed on this Mac, once the core has looked. */
  let installed = $state<EngineKind[]>([])
  let model = $state<string | null>(null)
  let effort = $state<string | null>(null)
  let titleEl: HTMLHeadingElement | undefined = $state()
  /** Picks the greeting: a new one each time the page is opened. */
  let heroSeed = $state(freshHeroSeed())

  const repo = $derived(repos.getById(repoId))
  const engine = $derived(pickedEngine ?? settings.values.defaultEngine)
  // Nothing to choose between with one engine, unless it isn't the one the thread would get.
  const engineChoices = $derived(
    installed.length > 1 || installed.some((kind) => kind !== engine)
      ? installed
      : [],
  )

  onMount(() => {
    void commands.detectEngines().then((result) => {
      if (result.status !== 'ok') return
      installed = result.data
        .filter((status) => status.installed)
        .map((status) => status.kind)
    })
  })

  // A model or effort is one engine's own.
  function pickEngine(next: EngineKind) {
    if (next === engine) return
    pickedEngine = next
    model = null
    effort = null
  }

  // Repos arrive with the first snapshot, and the chosen one can be removed in Settings.
  $effect(() => {
    const items = repos.items
    untrack(() => {
      if (!items.some((row) => row.id === repoId)) {
        repoId = resolveDefaultRepoId(items, settings.values.defaultRepo)
      }
    })
  })

  // Opening the page again, even from itself (⌘N), greets differently. Only a
  // navigation does: the repos landing or changing keeps the line on screen.
  onMount(() =>
    nav.onNavigate((to) => {
      if (to.view === 'newThread') heroSeed = freshHeroSeed(heroSeed)
    }),
  )

  $effect(() =>
    nav.onArrival(() => {
      if (nav.view !== 'newThread') return
      if (repos.items.length) focusPrompt()
      else titleEl?.focus()
    }),
  )

  $effect(() => {
    if (!repoOpen) return
    const handle = {
      close: () => (repoOpen = false),
      restoreFocus: focusPromptAfterPicker,
    }
    keyboardLayers.claimPopover(handle)
    return () => keyboardLayers.releasePopover(handle)
  })

  function onWindowKeydown(event: KeyboardEvent) {
    if (!shellDialogs.allows(event, 'pickRepo') || !repos.items.length) return
    event.preventDefault()
    // The list takes its arrow keys and ↵ through the focused trigger.
    repoTrigger?.focus()
    repoOpen = !repoOpen
  }

  async function submit(
    text: string,
    stay: boolean,
    attachments: ComposerAttachment[],
  ) {
    const id = repoId
    const workspaceId = await startThread({
      repoId: id,
      prompt: text,
      engine,
      model,
      effort,
      attachments,
    })
    if (!workspaceId) return false
    if (stay) return true
    // The greeting falls away and the conversation rises in, as on a first prompt in a thread.
    firstPromptTransition(
      () => openWorkspace(workspaceId),
      () => scene.glide(),
      enterConversation,
    )
    return true
  }

  // A new thread's skills come from the repo it will start in.
  const listSkills = $derived.by(() => {
    const id = repoId
    return () => commands.listRepoSkills(id)
  })
  const composer: ComposerTarget = $derived({
    draftKey: 'new-thread',
    inputLabel: 'Start a new thread',
    sendLabel: 'Start thread',
    placeholder: repo
      ? `What should we do in ${repo.name}?`
      : 'Add a repo to start a thread',
    disabled: !repo,
    send: submit,
    listSkills,
    promptHistory: [],
    stop: null,
    pickers,
  })
  const modelSource = $derived(
    draftOptions('model', engine, {
      get current() {
        return model
      },
      set: (next) => (model = next),
    }),
  )
  const effortSource = $derived(
    draftOptions('effort', engine, {
      get current() {
        return effort
      },
      set: (next) => (effort = next),
    }),
  )
</script>

<svelte:window onkeydown={onWindowKeydown} />

<section
  class="flex min-h-0 flex-1 flex-col"
  aria-labelledby="new-thread-title"
  data-od-id="new-thread"
>
  <!-- No visible title: just room to drag the window by, with the heading kept for screen readers. -->
  <header
    class="flex h-12 shrink-0 items-center px-4"
    data-tauri-drag-region
    use:windowDrag
  >
    <h1 bind:this={titleEl} id="new-thread-title" tabindex="-1" class="sr-only">
      New thread
    </h1>
  </header>

  <div class="relative flex min-h-0 flex-1 flex-col">
    <div class="@container min-h-0 flex-1 overflow-y-auto">
      <div class={HERO_COLUMN}>
        {#if repos.items.length}
          <ThreadHero greeting={heroSeed} />
        {:else}
          <div
            class="mt-auto flex flex-col items-start gap-3 pb-10"
            data-od-id="new-thread-no-repos"
          >
            <h2 class="text-4xl font-semibold tracking-tight">
              Add a repo to get started
            </h2>
            <p class="text-sm text-muted-foreground">
              Every thread works in its own worktree of a repo.
            </p>
            <Button
              variant="secondary"
              onclick={() => {
                openSettings({ section: 'repos' })
              }}
            >
              Add a repo
            </Button>
          </div>
        {/if}
      </div>
    </div>

    <ThreadComposer target={composer} />
  </div>
</section>

{#snippet pickers()}
  {#if repos.items.length}
    <label class="sr-only" for="new-thread-repo">Repository</label>
    <Select.Root
      type="single"
      bind:open={repoOpen}
      onOpenChangeComplete={(open) => {
        // Back to the prompt rather than the picker's button.
        if (!open) focusPromptAfterPicker()
      }}
      value={repoId}
      onValueChange={(value) => {
        if (value) repoId = value
      }}
    >
      <Select.Trigger
        bind:ref={repoTrigger}
        id="new-thread-repo"
        size="sm"
        class="glass-well h-7 max-w-[168px] min-w-0 shrink gap-1.5 rounded-[9px] border-transparent text-xs"
        title="The worktree is created from this repo ({shortcutLabel(
          'pickRepo',
        )})"
        data-od-id="new-thread-repo"
      >
        <Folder class="size-3.5 shrink-0 opacity-70" aria-hidden="true" />
        <span class="truncate">{repo?.name ?? 'Pick a repository'}</span>
      </Select.Trigger>
      <Select.Content>
        {#each repos.items as row (row.id)}
          <Select.Item value={row.id} label={row.name}>
            {row.name}
          </Select.Item>
        {/each}
      </Select.Content>
    </Select.Root>
    {#if engineChoices.length}
      <EnginePicker {engine} engines={engineChoices} onPick={pickEngine} />
    {/if}
    <ThreadOptionPicker kind="model" source={modelSource} />
    <ThreadOptionPicker kind="effort" source={effortSource} />
  {/if}
{/snippet}
