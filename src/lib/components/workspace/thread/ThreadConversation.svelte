<!--
  A thread's conversation: the scrolling timeline with find, follows the newest message while
  you're at the end, pops in what's new and announces it.
-->
<script lang="ts" module>
  import { SvelteSet } from 'svelte/reactivity'

  // A registry nothing renders; the reactive state is the sets inside it.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const foldsByThread = new Map<string, SvelteSet<string>>()

  function foldsFor(threadId: string) {
    let folds = foldsByThread.get(threadId)
    if (!folds) {
      folds = new SvelteSet<string>()
      foldsByThread.set(threadId, folds)
    }
    return folds
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte'
  import { onDestroy, onMount, tick, untrack } from 'svelte'
  import type { ClassValue } from 'svelte/elements'
  import { createVirtualizer } from '@tanstack/svelte-virtual'
  import { Button } from '$lib/components/ui/button'
  import {
    enterConversation,
    provideConversation,
  } from '$lib/thread/conversation-motion'
  import { threadTimeline } from '$lib/thread/timeline-store.svelte'
  import { newestAgentAnnouncement } from '$lib/thread/announce'
  import { createEntryScope } from '$lib/thread/entering'
  import { buildTimelineRows } from '$lib/thread/timeline-rows'
  import { rowKey } from '$lib/thread/find'
  import { estimateRowHeight } from '$lib/thread/row-estimate'
  import { prefetchThreadMedia } from '$lib/thread/reply/prefetch-media'
  import type { TimelineRow } from '$lib/thread/timeline-types'
  import type { ConversationSource, RowContext } from './rows/context'
  import { runCollapses } from './rows/tool-run'
  import ThreadFind from './ThreadFind.svelte'
  import { HERO_COLUMN, showsHero } from './ThreadHero.svelte'
  import TimelineMessages from './TimelineMessages.svelte'

  let {
    threadId,
    model = '',
    source,
    shown = true,
    odId,
    contentClass,
    padBottom,
    hero,
    intro,
    aside,
  }: {
    threadId: string
    /** The model's name, over each of the agent's turns; none shows just the time. */
    model?: string
    /** Where its edits, media and links resolve. */
    source: ConversationSource
    /** On screen rather than under a slide-out; coming back lands on the newest message. */
    shown?: boolean
    odId?: string
    /** Around the timeline; the greeting has its own column. */
    contentClass?: ClassValue
    padBottom?: string
    /** Shown instead of the timeline while the conversation is empty. */
    hero?: Snippet<[nowMs: number]>
    /** Above the timeline. */
    intro?: Snippet<[nowMs: number]>
    /** Beside the scrolling conversation. */
    aside?: Snippet
  } = $props()

  const part = provideConversation()

  const view = $derived(threadTimeline.threadView(threadId))
  const conversationId = $derived(view.conversation.id)
  const loaded = $derived(view.loaded)
  const generation = $derived(view.generation)
  const showHero = $derived(Boolean(hero) && showsHero(view))
  const rows = $derived(buildTimelineRows(view.items, model))
  const useVirtual = $derived(rows.length > 150)

  let scrollEl: HTMLElement | undefined = $state()
  let contentEl: HTMLElement | undefined = $state()
  let announceText = $state('')
  let nowMs = $state(Date.now())

  $effect(() => threadTimeline.watch(threadId))

  // Media resolves before its row draws, so rows come on screen at their full height.
  $effect(() => {
    prefetchThreadMedia(
      view.items,
      source.workspace?.workdir,
      view.activeIds.reply,
    )
  })

  onMount(() => {
    const timer = setInterval(() => {
      nowMs = Date.now()
    }, 60_000)
    return () => clearInterval(timer)
  })

  // Snapshot what the thread already shows when it opens, or switches to another
  // conversation; only rows after that animate. Rows read from the store, older pages
  // included, were already there.
  const entries = $derived.by(() => {
    void threadId
    void conversationId
    void loaded
    void generation
    return untrack(() => createEntryScope(rows))
  })

  // Made here rather than where a row first reads it: a set made inside the reading row's own
  // derived isn't tracked by it, so opening a fold wouldn't redraw.
  const openFolds = $derived(foldsFor(threadId))

  // Drawn rows by key; a long thread only draws the rows near the screen.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const rowEls = new Map<string, HTMLElement>()
  let awaitedRow: {
    key: string
    done: (row: HTMLElement | null) => void
  } | null = null

  function trackRow(node: HTMLElement, key: string) {
    const track = (next: string) => {
      key = next
      rowEls.set(key, node)
      if (awaitedRow?.key === key) {
        awaitedRow.done(node)
        awaitedRow = null
      }
    }
    const untrackRow = () => {
      if (rowEls.get(key) === node) rowEls.delete(key)
    }
    track(key)
    return {
      update(next: string) {
        untrackRow()
        track(next)
      },
      destroy: untrackRow,
    }
  }

  /** The fold a row draws closed until opened, if any. */
  function foldOf(row: TimelineRow): string | null {
    if (row.kind === 'speaker') return null
    const item = row.item
    if (item.kind === 'thought') return item.id
    if (
      item.kind === 'toolRun' &&
      runCollapses(item.steps, item.id === view.activeIds.run)
    )
      return item.id
    return null
  }

  /**
   * Opens row `index`'s fold and resolves its element once drawn, or null when it isn't. With
   * `scroll`, a long thread first brings a row it hasn't drawn on screen.
   */
  async function revealRow(
    index: number,
    scroll: boolean,
  ): Promise<HTMLElement | null> {
    const row = rows[index]
    if (!row) return null
    const fold = foldOf(row)
    if (fold) openFolds.add(fold)
    const key = rowKey(row)
    let element = rowEls.get(key) ?? null
    if (!element && scroll && useVirtual) {
      awaitedRow?.done(null)
      const drawn = new Promise<HTMLElement | null>((done) => {
        awaitedRow = { key, done }
      })
      $virtualizer.scrollToIndex(index, { align: 'center' })
      element = await drawn
    }
    await tick()
    return element
  }

  onDestroy(() => awaitedRow?.done(null))

  const ctx: RowContext = {
    get entries() {
      return entries
    },
    get nowMs() {
      return nowMs
    },
    get activeIds() {
      return view.activeIds
    },
    get progressIds() {
      return view.progressIds
    },
    get openFolds() {
      return openFolds
    },
    trackRow,
    findPr: (repoFullName, num) => source.findPr(repoFullName, num),
    get workspace() {
      return source.workspace
    },
  }

  // Switching conversation within a thread (new session, resume) rises the new one in.
  let shownConversation = ''
  $effect(() => {
    const key = `${threadId}:${conversationId}`
    const previous = shownConversation
    shownConversation = key
    if (previous && previous !== key && previous.startsWith(`${threadId}:`)) {
      void tick().then(enterConversation)
    }
  })

  let loadingOlder = $state(false)

  async function showEarlier() {
    const scroller = scrollEl
    if (!scroller || loadingOlder) return
    loadingOlder = true
    pinnedToBottom = false
    const height = scroller.scrollHeight
    const top = scroller.scrollTop
    await threadTimeline.loadOlder(threadId)
    await tick()
    // Stays on the same message as the rows above it appear.
    scroller.scrollTop = top + scroller.scrollHeight - height
    loadingOlder = false
  }

  // Whether the reader is at the bottom; streamed replies grow a row without adding one,
  // so follow height changes while pinned instead of only on new rows.
  let pinnedToBottom = true
  // The last scrollTop we saw or set, and when the reader last touched the thread. Only the
  // reader moving up unpins: the virtual list also moves scrollTop up when rows re-measure.
  let lastScrollTop = 0
  let readerInputAt = 0
  const READER_INPUT_MS = 500

  /** Back to the newest message, and following it again. */
  export function followEnd() {
    pinnedToBottom = true
    void tick().then(() => {
      if (scrollEl) scrollTo(scrollEl)
      keepFollowing()
    })
  }

  let prevThreadId: string | null = null
  let prevItemCount = 0
  $effect(() => {
    const count = view.items.length
    untrack(() => {
      if (threadId !== prevThreadId) {
        prevThreadId = threadId
        prevItemCount = count
        followEnd()
        return
      }
      if (count > prevItemCount && prevItemCount > 0) {
        const text = newestAgentAnnouncement(view.items)
        if (text) announceText = text
        if (stillFollowing()) followEnd()
      }
      prevItemCount = count
    })
  })

  // Every chunk changes the items; resize notifications alone can be dropped.
  $effect(() => {
    void view.items
    untrack(() => {
      if (pinnedToBottom) keepFollowing()
    })
  })

  $effect(() => {
    if (shown) untrack(followEnd)
  })

  // Keyed by row, not position: loading older messages shifts every index, and by position
  // each row would inherit another's measured height and jump as it re-measured. The thread is
  // in the key too: the list outlives a switch to another thread, whose `reply-<seq>` keys repeat
  // this one's, and its rows drew at this thread's heights until they re-measured.
  const rowKeyAt = (index: number) => {
    const row = rows[index]
    return row ? `${threadId}:${rowKey(row)}` : index
  }
  const estimateAt = (index: number) => estimateRowHeight(rows[index])

  const virtualizer = createVirtualizer<HTMLElement, Element>({
    count: 0,
    getScrollElement: () => scrollEl ?? null,
    estimateSize: estimateAt,
    getItemKey: rowKeyAt,
    overscan: 8,
  })

  // When a row above the fold re-measures, the list shifts scrollTop from the offset it last
  // saw, which lags our own writes, so following the end got yanked back up for a frame.
  // While pinned the follow loop owns the scroll; scrolled up, the list keeps the reader's place.
  Object.defineProperty(
    $virtualizer,
    'shouldAdjustScrollPositionOnItemSizeChange',
    { get: () => (pinnedToBottom ? () => false : undefined) },
  )

  $effect(() => {
    const count = rows.length
    const element = scrollEl
    untrack(() => {
      $virtualizer.setOptions({
        count,
        getScrollElement: () => element ?? null,
      })
    })
  })

  $effect(() => {
    const scroller = scrollEl
    const content = contentEl
    if (!scroller || !content) return
    const onScroll = () => {
      pinnedToBottom = !readerScrolledUp(scroller)
      lastScrollTop = scroller.scrollTop
    }
    const onReaderInput = () => {
      readerInputAt = performance.now()
    }
    // WebKit scrolls off the main thread, so the follow loop can land before scrollTop
    // moves; an upward wheel unpins straight away instead of waiting for the scroll.
    const onWheel = (event: WheelEvent) => {
      onReaderInput()
      if (event.deltaY < 0 && scroller.scrollTop > 0) pinnedToBottom = false
    }
    const inputs = ['touchmove', 'keydown', 'pointerdown'] as const
    scroller.addEventListener('scroll', onScroll, { passive: true })
    scroller.addEventListener('wheel', onWheel, { passive: true })
    for (const name of inputs) {
      scroller.addEventListener(name, onReaderInput, { passive: true })
    }
    return () => {
      scroller.removeEventListener('scroll', onScroll)
      scroller.removeEventListener('wheel', onWheel)
      for (const name of inputs)
        scroller.removeEventListener(name, onReaderInput)
    }
  })

  // A short thread grows as its content does. A long one is followed by its rows alone: the
  // column holding them resizes in the same frame they re-measure, and observing both made
  // the browser put off the column's notice to the next frame ("ResizeObserver loop"), which
  // painted a frame at the old offset.
  $effect(() => {
    const content = contentEl
    if (!content || useVirtual) return
    followObserver.observe(content)
    return () => followObserver.unobserve(content)
  })

  // Follows the end as content grows. Virtual rows are positioned absolutely, so a row that
  // grows (a reply typing out) can outrun the list's measured height; they're observed too.
  // Observers fire after layout but before paint, so catching up here means the frame never
  // shows the old offset; waiting for the next frame painted a jump on every re-measure.
  // Scrolled up to read, there's nothing to follow: no frame is asked for.
  const followObserver = new ResizeObserver(() => {
    if (!pinnedToBottom) return
    if (scrollEl && stillFollowing()) scrollTo(scrollEl)
    keepFollowing()
  })

  // WebKit drops resize notifications when rows re-measure in the same frame, so once
  // something grows, re-check every frame until the end has held still for a moment.
  const SETTLE_FRAMES = 8
  let followFrame = 0
  let stillFrames = 0

  function keepFollowing() {
    stillFrames = 0
    if (!followFrame) followFrame = requestAnimationFrame(followStep)
  }

  function followStep() {
    followFrame = 0
    const scroller = scrollEl
    if (!scroller || !stillFollowing()) return
    const behind =
      scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop
    if (behind > 1) {
      scrollTo(scroller)
      stillFrames = 0
    } else {
      stillFrames += 1
    }
    if (stillFrames < SETTLE_FRAMES)
      followFrame = requestAnimationFrame(followStep)
  }

  onDestroy(() => {
    followObserver.disconnect()
    cancelAnimationFrame(followFrame)
  })

  function scrollTo(scroller: HTMLElement) {
    scroller.scrollTop = scroller.scrollHeight
    lastScrollTop = scroller.scrollTop
  }

  // Any upward move by the reader unpins, however small: trackpads scroll a few pixels per
  // event, and following would snap each one back before it added up to a real distance.
  function readerScrolledUp(scroller: HTMLElement) {
    const top = scroller.scrollTop
    const byReader = performance.now() - readerInputAt < READER_INPUT_MS
    if (byReader && top < lastScrollTop - 1) return true
    // Already reading further up and not moving down: still up. Skips reading the height,
    // which made the browser lay out the rows the list had just drawn mid-scroll, every event.
    if (!pinnedToBottom && top <= lastScrollTop) return true
    const gap = scroller.scrollHeight - top - scroller.clientHeight
    if (gap < 80) return false
    return !pinnedToBottom
  }

  // Checked before the scroll event lands, so a row arriving right after the reader
  // scrolls up doesn't pull them back down.
  function stillFollowing() {
    return pinnedToBottom && (!scrollEl || !readerScrolledUp(scrollEl))
  }

  function measureRow(node: HTMLElement) {
    $virtualizer.measureElement(node)
    followObserver.observe(node)
    return { destroy: () => followObserver.unobserve(node) }
  }
</script>

<div class="relative flex min-h-0 flex-1 flex-col">
  <ThreadFind
    {rows}
    {contentEl}
    {revealRow}
    onScrollAway={() => {
      pinnedToBottom = false
    }}
  />
  {@render aside?.()}
  <div
    id="thread-scroll"
    bind:this={scrollEl}
    class="@container min-h-0 flex-1 overflow-y-auto"
    style:padding-right="var(--references-gutter, 0)"
    data-od-id={odId}
  >
    <div
      bind:this={contentEl}
      class={showHero
        ? HERO_COLUMN
        : [
            'mx-auto w-full max-w-(--thread-column) px-4 select-text',
            contentClass,
          ]}
      style:padding-bottom={showHero ? undefined : padBottom}
    >
      {#if !view.loaded}
        <!-- Reads in a moment; a greeting here would flash before the conversation. -->
      {:else if showHero}
        {@render hero?.(nowMs)}
      {:else if intro}
        <div use:part>
          {@render intro(nowMs)}
        </div>
      {/if}

      {#if view.hasOlder && !showHero}
        <div class="mt-3 flex justify-center">
          <Button
            variant="ghost"
            size="sm"
            data-od-id="thread-show-earlier"
            disabled={loadingOlder}
            onclick={showEarlier}
          >
            Show earlier messages
          </Button>
        </div>
      {/if}

      <ol
        class={['space-y-2', intro && 'mt-4', showHero && 'hidden']}
        aria-label="Conversation"
        id="timeline"
        use:part
      >
        {#if useVirtual}
          <div
            style={`height: ${$virtualizer.getTotalSize()}px; position: relative;`}
          >
            {#each $virtualizer.getVirtualItems() as virtualRow (virtualRow.key)}
              {@const row = rows[virtualRow.index]}
              <div
                data-index={virtualRow.index}
                use:measureRow
                class="pb-2"
                style={`position: absolute; top: 0; left: 0; width: 100%; transform: translateY(${virtualRow.start}px);`}
              >
                {#if row}
                  <TimelineMessages rows={[row]} {ctx} />
                {/if}
              </div>
            {/each}
          </div>
        {:else}
          <TimelineMessages {rows} {ctx} />
        {/if}
      </ol>
    </div>
  </div>
</div>

<div id="thread-announce" class="sr-only" aria-live="polite">
  {announceText}
</div>
