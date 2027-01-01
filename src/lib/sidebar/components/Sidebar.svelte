<script lang="ts">
  import { openSettings } from '$lib/settings/open'
  import { navigate } from '$lib/core/nav.svelte'
  import { windowDrag } from '$lib/primitives/window-drag'
  import { readPref, writePref } from '$lib/primitives/local-pref'
  import { onMount } from 'svelte'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { isDevBuild } from '$lib/build-mode'
  import { Button } from '$lib/components/ui/button'
  import * as ScrollArea from '$lib/components/ui/scroll-area'
  import * as Tooltip from '$lib/components/ui/tooltip'
  import { memory } from '$lib/state'
  import { nav } from '$lib/core/nav.svelte'
  import { clickup } from '$lib/clickup/store.svelte'
  import { palette } from '$lib/command-palette/store.svelte'
  import { shortcutLabel } from '$lib/keyboard/shortcuts'
  import { cubicOut } from 'svelte/easing'
  import { flip } from 'svelte/animate'
  import { fade, fly, slide } from 'svelte/transition'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import ChartColumn from '@lucide/svelte/icons/chart-column'
  import Cpu from '@lucide/svelte/icons/cpu'
  import Kanban from '@lucide/svelte/icons/square-kanban'
  import Sparkle from '@lucide/svelte/icons/sparkle'
  import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal'
  import MessageSquarePlus from '@lucide/svelte/icons/message-square-plus'
  import ThreadListRow from './ThreadListRow.svelte'
  import { motionMs } from '$lib/motion'
  import {
    sidebarWorkspaces,
    type ThreadListRowItem,
  } from '$lib/sidebar/thread-list-store.svelte'
  import { cn } from '$lib/utils'

  const WORKING_OPEN_KEY = 'cormux-sidebar-working-open'
  const SNOOZED_OPEN_KEY = 'cormux-sidebar-snoozed-open'

  // Full screen hides the traffic lights, so their row collapses and the sidebar moves up.
  let fullscreen = $state(false)

  // Working threads are out of the way until you ask to see them.
  let workingOpen = $state(readPref(WORKING_OPEN_KEY) === 'true')

  function toggleWorking() {
    workingOpen = !workingOpen
    writePref(WORKING_OPEN_KEY, String(workingOpen))
  }

  // Snoozed threads are out of sight, like working ones.
  let snoozedOpen = $state(readPref(SNOOZED_OPEN_KEY) === 'true')

  function toggleSnoozed() {
    snoozedOpen = !snoozedOpen
    writePref(SNOOZED_OPEN_KEY, String(snoozedOpen))
  }

  const threadRows = $derived(sidebarWorkspaces.sections.threads)
  const workingRows = $derived(sidebarWorkspaces.sections.working)
  const snoozedRows = $derived(sidebarWorkspaces.sections.snoozed)

  // Keeps the rows' ages current.
  let nowMs = $state(Date.now())

  onMount(() => {
    const timer = setInterval(() => (nowMs = Date.now()), 60_000)
    return () => clearInterval(timer)
  })

  onMount(() => {
    const win = getCurrentWindow()
    const sync = () =>
      void win
        .isFullscreen()
        .then((value) => (fullscreen = Boolean(value)))
        .catch(() => {})
    sync()
    let unlisten: (() => void) | undefined
    let disposed = false
    // Entering or leaving full screen resizes the window.
    void win.onResized(sync).then((stop) => {
      if (disposed) stop()
      else unlisten = stop
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  })
</script>

{#snippet rows(items: ThreadListRowItem[])}
  {#each items as item (item.id)}
    <li
      animate:flip={{ duration: motionMs(320), easing: cubicOut }}
      in:fly={{ y: -10, duration: motionMs(240), easing: cubicOut }}
      out:fade={{ duration: motionMs(140) }}
    >
      <ThreadListRow {item} {nowMs} />
    </li>
  {/each}
{/snippet}

<nav
  class="sidebar-nav grid h-full min-h-0 grid-rows-[auto_auto_minmax(0,1fr)_auto] px-3.5 pb-3.5"
  aria-label="Sidebar"
>
  <div
    class={fullscreen ? 'titlebar h-3.5' : 'titlebar h-[52px]'}
    data-tauri-drag-region
    data-od-id="sidebar-titlebar"
    use:windowDrag
  ></div>

  <div class="grid gap-0.5 pb-2">
    <button
      type="button"
      class="glass-well mb-2 flex h-[34px] w-full items-center gap-2 rounded-[10px] pr-1.5 pl-2.5 text-left text-sm text-muted-foreground transition-[background-color,color] duration-(--dur-fast) outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
      aria-label="Search or run a command (Command K)"
      data-od-id="sidebar-command-bar"
      onclick={() => palette.toggle()}
    >
      <Sparkle class="size-3.5 shrink-0 text-primary" aria-hidden="true" />
      <span class="min-w-0 flex-1 truncate">Search or start…</span>
      <kbd
        class="rounded-md bg-foreground/10 px-1.5 py-1 font-mono text-[10px] leading-none"
        aria-hidden="true">{shortcutLabel('palette')}</kbd
      >
    </button>

    <Button
      variant="ghost"
      class="h-[30px] w-full justify-start gap-2 px-2 text-sm font-normal text-muted-foreground hover:text-foreground aria-[current=page]:bg-sidebar-accent aria-[current=page]:text-sidebar-foreground"
      aria-current={nav.view === 'newThread' ? 'page' : undefined}
      data-od-id="nav-new-thread"
      onclick={() => navigate({ view: 'newThread' })}
    >
      <MessageSquarePlus
        class="size-4 shrink-0 opacity-80"
        aria-hidden="true"
      />
      <span class="flex-1 text-left">New thread</span>
      <kbd
        class="font-mono text-[10px] text-muted-foreground/80"
        aria-hidden="true">{shortcutLabel('newThread')}</kbd
      >
    </Button>

    {#if clickup.configured}
      <Button
        variant="ghost"
        class="h-[30px] w-full justify-start gap-2 px-2 text-sm font-normal text-muted-foreground hover:text-foreground aria-[current=page]:bg-sidebar-accent aria-[current=page]:text-sidebar-foreground"
        aria-current={nav.view === 'sprint' ? 'page' : undefined}
        onclick={() => navigate({ view: 'sprint' })}
      >
        <Kanban class="size-4 shrink-0 opacity-80" aria-hidden="true" />
        <span class="flex-1 text-left">Sprint</span>
        {#if clickup.progress.openTasks > 0}
          <span
            class="font-mono text-[10px] text-muted-foreground/80"
            title="Open tasks">{clickup.progress.openTasks}</span
          >
        {/if}
      </Button>
    {/if}

    <Button
      variant="ghost"
      class="h-[30px] w-full justify-start gap-2 px-2 text-sm font-normal text-muted-foreground hover:text-foreground aria-[current=page]:bg-sidebar-accent aria-[current=page]:text-sidebar-foreground"
      aria-current={nav.view === 'usage' ? 'page' : undefined}
      data-od-id="nav-usage"
      onclick={() => navigate({ view: 'usage' })}
    >
      <ChartColumn class="size-4 shrink-0 opacity-80" aria-hidden="true" />
      <span class="flex-1 text-left">Usage</span>
    </Button>
  </div>

  <ScrollArea.Root class="sidebar-scroll -mx-2 min-h-0 flex-1 px-2">
    <div class="flex flex-col">
      <div
        class="flex items-center justify-between px-2 pt-4 pb-1.5 text-[11px] font-semibold text-muted-foreground"
        id="side-threads-label"
      >
        <span>Threads</span>
        <span class="font-mono tracking-normal normal-case"
          >{threadRows.length}</span
        >
      </div>
      {#if sidebarWorkspaces.items.length === 0}
        <p class="px-2 py-1.5 text-xs text-muted-foreground">No threads yet</p>
      {:else}
        <!-- What needs you first; ⌘1–⌘9 follow this order (thread-list-store.svelte.ts). -->
        <ul
          class="grid list-none gap-1 p-0"
          aria-labelledby="side-threads-label"
          data-od-id="thread-list"
        >
          {@render rows(threadRows)}
        </ul>
      {/if}
      {#if workingRows.length > 0}
        <button
          type="button"
          class="mt-3 flex items-center gap-1 rounded-md px-2 py-1.5 text-left text-[11px] font-semibold text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
          id="side-working-label"
          aria-expanded={workingOpen}
          data-od-id="working-toggle"
          onclick={toggleWorking}
        >
          <ChevronRight
            class={cn(
              'size-3 shrink-0 transition-transform duration-(--dur-fast)',
              workingOpen && 'rotate-90',
            )}
            aria-hidden="true"
          />
          <span class="flex-1">Working</span>
          <span class="font-mono tracking-normal normal-case"
            >{workingRows.length}</span
          >
        </button>
        {#if workingOpen}
          <ul
            class="grid list-none gap-1 p-0"
            aria-labelledby="side-working-label"
            data-od-id="working-list"
            transition:slide={{ duration: motionMs(200), easing: cubicOut }}
          >
            {@render rows(workingRows)}
          </ul>
        {/if}
      {/if}
      {#if snoozedRows.length > 0}
        <button
          type="button"
          class="mt-3 flex items-center gap-1 rounded-md px-2 py-1.5 text-left text-[11px] font-semibold text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
          id="side-snoozed-label"
          aria-expanded={snoozedOpen}
          data-od-id="snoozed-toggle"
          onclick={toggleSnoozed}
        >
          <ChevronRight
            class={cn(
              'size-3 shrink-0 transition-transform duration-(--dur-fast)',
              snoozedOpen && 'rotate-90',
            )}
            aria-hidden="true"
          />
          <span class="flex-1">Snoozed</span>
          <span class="font-mono tracking-normal normal-case"
            >{snoozedRows.length}</span
          >
        </button>
        {#if snoozedOpen}
          <ul
            class="grid list-none gap-1 p-0"
            aria-labelledby="side-snoozed-label"
            data-od-id="snoozed-list"
            transition:slide={{ duration: motionMs(200), easing: cubicOut }}
          >
            {@render rows(snoozedRows)}
          </ul>
        {/if}
      {/if}
    </div>
  </ScrollArea.Root>

  <div class="flex items-center gap-2 px-2 pt-2">
    <div class="flex min-w-0 flex-1 items-center">
      <Tooltip.Root>
        <Tooltip.Trigger
          class="flex cursor-default items-center gap-2 rounded-sm text-xs text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
          aria-label={`Memory used: ${memory.label}`}
        >
          <Cpu class="size-3.5 shrink-0" aria-hidden="true" />
          <span class="font-mono tabular-nums">{memory.label}</span>
        </Tooltip.Trigger>
        <Tooltip.Content side="top">Memory used</Tooltip.Content>
      </Tooltip.Root>
      {#if isDevBuild}
        <span
          class="ml-2 rounded-md bg-warning px-1.5 py-0.5 font-mono text-[10px] font-bold tracking-wider text-background"
          title="Development build, with its own data"
          data-od-id="dev-build-badge">DEV</span
        >
      {/if}
    </div>
    <Button
      variant="ghost"
      size="icon"
      class="size-8 shrink-0 aria-[current=page]:bg-sidebar-accent aria-[current=page]:text-sidebar-foreground"
      aria-label="Settings"
      title="Settings"
      aria-current={nav.view === 'settings' ? 'page' : undefined}
      onclick={() => openSettings()}
    >
      <SlidersHorizontal class="size-4" aria-hidden="true" />
    </Button>
  </div>
</nav>
