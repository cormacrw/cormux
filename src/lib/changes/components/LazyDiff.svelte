<script lang="ts" module>
  // The diff viewer brings every highlight.js grammar, so it loads with the first diff.
  let diffView: Promise<typeof import('./ChangesDiffView.svelte')> | undefined
  const loadDiffView = () => (diffView ??= import('./ChangesDiffView.svelte'))

  // A diff mounts once it comes this near the scroller's edge, and unmounts again past the
  // second, further margin: the gap between them stops one at the edge flickering in and out.
  const MOUNT_MARGIN = '800px 0px'
  const UNMOUNT_MARGIN = '2400px 0px'
</script>

<script lang="ts">
  import type { Component } from 'svelte'
  import { changesUi } from '$lib/changes/changes-ui.svelte'
  import { diffComments } from '$lib/changes/diff-comments.svelte'
  import { afterPaint } from '$lib/changes/mount-queue'
  import { SKELETON_WIDTHS } from '$lib/primitives/skeleton'
  import type { DiffFile } from '$lib/ipc/bindings'
  import { appearance } from '$lib/state'

  let {
    workspaceId,
    branch,
    file,
    scroller,
  }: {
    workspaceId: string
    branch: string | null
    file: DiffFile
    /** The list's scroller: it clips, so it's the root a diff waits to come near. */
    scroller: HTMLElement | undefined
  } = $props()

  // Highlighting a diff is the slow part of the Git tab, so each one waits until it scrolls
  // near view, then mounts in a frame of its own. One scrolled far away unmounts, so a big PR
  // doesn't keep every file's DOM alive; its placeholder keeps the height it had.
  let DiffView =
    $state.raw<
      Component<{ workspaceId: string; branch: string | null; file: DiffFile }>
    >()
  let shown = $state(false)
  let host: HTMLDivElement | undefined = $state()
  // A diff someone clicked or typed in keeps its state (an open comment box, expanded lines),
  // so it stays mounted.
  let touched = false

  /** The height the diff had when it last unmounted, and what it was laid out for. */
  let reserved = $state<{
    height: number
    /** Its height without the comment rows under its lines. */
    bare: number
    layout: string
    comments: string
  }>()

  const lineCount = $derived(
    file.hunks.reduce(
      (lines, hunk) => lines + 1 + hunk.body.split('\n').length,
      0,
    ),
  )
  // The comments it draws under its lines: ones sent or deleted while it was away would leave
  // it shorter than the height it left behind, so it comes back at its height without them.
  const comments = $derived(
    diffComments
      .forFile(workspaceId, branch, file.path)
      .map((comment) => `${comment.id}:${comment.body.length}`)
      .join(','),
  )
  // A refreshed diff arrives as new objects, so what it's laid out for is compared by value.
  const layout = $derived(
    `${changesUi.diffMode}:${appearance.codeFontSize}:${file.path}:${lineCount}`,
  )
  // The height it last had, if it'd be laid out the same way; else roughly the rendered height,
  // so the scrollbar doesn't jump as diffs mount.
  const placeholderHeight = $derived(
    reserved?.layout !== layout
      ? lineCount * 20
      : reserved.comments === comments
        ? reserved.height
        : reserved.bare,
  )
  const skeletonLines = $derived(
    SKELETON_WIDTHS.slice(0, Math.min(lineCount, SKELETON_WIDTHS.length)),
  )

  /** How tall its comment rows stand, counting once rows side by side in a split diff. */
  function commentRowsHeight(element: HTMLElement): number {
    const spans = Array.from(
      element.querySelectorAll('.diff-comment-row'),
      (row) => (row.closest('tr') ?? row).getBoundingClientRect(),
    ).sort((a, b) => a.top - b.top)
    let total = 0
    let reached = -Infinity
    for (const { top, bottom } of spans) {
      total += Math.max(0, bottom - Math.max(top, reached))
      reached = Math.max(reached, bottom)
    }
    return total
  }

  $effect(() => {
    if (shown || !host || !scroller) return
    let stopped = false
    let cancel: (() => void) | undefined
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return
        observer.disconnect()
        void loadDiffView().then((view) => {
          if (stopped) return
          cancel = afterPaint(() => {
            DiffView = view.default
            shown = true
          })
        })
      },
      // A margin on the viewport would do nothing inside the clipping scroller.
      { root: scroller, rootMargin: MOUNT_MARGIN },
    )
    observer.observe(host)
    return () => {
      stopped = true
      observer.disconnect()
      cancel?.()
    }
  })

  $effect(() => {
    if (!shown || !host || !scroller) return
    const element = host
    const observer = new IntersectionObserver(
      (entries) => {
        if (touched || entries.some((entry) => entry.isIntersecting)) return
        if (element.contains(document.activeElement)) return
        // Measured before it goes, so the placeholder takes its exact place.
        const height = element.getBoundingClientRect().height
        reserved = {
          height,
          bare: height - commentRowsHeight(element),
          layout,
          comments,
        }
        shown = false
      },
      { root: scroller, rootMargin: UNMOUNT_MARGIN },
    )
    observer.observe(element)
    return () => observer.disconnect()
  })
</script>

<div
  bind:this={host}
  role="presentation"
  onpointerdown={() => (touched = true)}
  onfocusin={() => (touched = true)}
>
  {#if shown && DiffView}
    <DiffView {workspaceId} {branch} {file} />
  {:else}
    <div
      class="flex flex-col gap-2.5 overflow-hidden px-3 py-3"
      style:height="{placeholderHeight}px"
      aria-hidden="true"
    >
      {#each skeletonLines as width, index (index)}
        <span class="skeleton-bar h-2.5 shrink-0" style:width></span>
      {/each}
    </div>
  {/if}
</div>
