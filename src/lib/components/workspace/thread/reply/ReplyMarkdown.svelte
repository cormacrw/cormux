<script lang="ts">
  import { mount, unmount, untrack } from 'svelte'
  import {
    addCopyButtons,
    copyClicked,
    openClickedLink,
    showCopied,
  } from '$lib/components/markdown/markdown-clicks'
  import { copyFeedback } from '$lib/primitives/copy-feedback.svelte'
  import {
    enhanceMarkdown,
    fileRefAt,
    inReplyBlock,
    markReplyBlock,
    REPLY_BLOCK,
    type FindPullRequest,
  } from '$lib/thread/enhance-markdown'
  import {
    INLINE_MEDIA_ATTR,
    mediaKindForSource,
  } from '$lib/thread/reply/media'
  import { GrowingProse, parseProse } from '$lib/thread/reply/parse'
  import { proseParts } from '$lib/thread/reply/prose-parts'
  import { replyMarkdown } from '$lib/thread/reply/render-markdown'
  import MediaCompare from './MediaCompare.svelte'
  import ReplyBlock from './ReplyBlock.svelte'
  import ThreadMedia from './ThreadMedia.svelte'

  let {
    text,
    streaming = false,
    cursor,
    workdir,
    asOfMs,
    findPr,
    revealFile,
  }: {
    /** Chat markdown: a reply's prose or a thought. */
    text: string
    /** Still being written: its last block may not be finished, and isn't cached. */
    streaming?: boolean
    /** A ▎ cursor blinks at the end of the last line; by default, while `streaming`. */
    cursor?: boolean
    /** The thread's worktree; relative file and media references resolve against it. */
    workdir?: string
    /** When the reply was written, so the media it shows is the version it showed. */
    asOfMs?: number
    /** Pull requests Cormux knows, so a link to one renders as a card with its state. */
    findPr?: FindPullRequest
    /** Opens a file in Changes; without it, file references stay plain text. */
    revealFile?: (path: string, line?: number | null) => void
  } = $props()

  // Text still being written is lexed again only from its last blocks, on each frame, and only
  // its newest block renders again.
  const growing = new GrowingProse()
  const newestBlock = replyMarkdown.growing()
  // Bumped to draw a fence's unhighlighted end in colour when no more text comes to do it.
  let settle = $state(0)
  const parts = $derived.by(() => {
    void settle
    return proseParts(
      streaming ? growing.segments(text) : parseProse(text, { streaming }),
      streaming,
      newestBlock,
    )
  })
  const showCursor = $derived(cursor ?? streaming)

  $effect(() => {
    void parts
    if (!streaming) return
    const wait = untrack(() => newestBlock.settlesIn())
    if (wait === null) return
    const timer = setTimeout(() => (settle += 1), wait)
    return () => clearTimeout(timer)
  })

  let root: HTMLDivElement | undefined = $state()
  let cursorEl: HTMLSpanElement | null = null

  // The markdown is re-rendered on every character, so one cursor node is moved to the end of
  // the newest line each time. Restarting the blink keeps it solid while typing, like an editor.
  $effect(() => {
    void parts
    const container = root
    if (!container) return
    if (!showCursor) {
      cursorEl?.remove()
      return
    }
    if (!cursorEl) {
      cursorEl = document.createElement('span')
      cursorEl.className = 'type-cursor'
      cursorEl.textContent = '▎'
      cursorEl.setAttribute('aria-hidden', 'true')
    }
    // Only the newest block can hold the end of the text.
    const last = container.lastElementChild
    const newest = last === cursorEl ? last.previousElementSibling : last
    const blocks = newest?.querySelectorAll(
      'p, li, pre code, blockquote, th, td',
    )
    ;(blocks?.[blocks.length - 1] ?? newest ?? container).append(cursorEl)
    for (const animation of cursorEl.getAnimations()) animation.currentTime = 0
  })

  // Not mid-typing: this walks the whole reply, and it'd run every frame.
  $effect(() => {
    void parts
    const container = root
    if (!container || streaming) return
    const mounted = mountInlineMedia(container)
    untrack(() =>
      enhanceMarkdown(container, { workdir, findPr, fileRefs: !!revealFile }),
    )
    addCopyButtons(container)
    return () => {
      for (const component of mounted) void unmount(component)
    }
  })

  const clipboard = copyFeedback()
  $effect(() => {
    const copied = clipboard.copied
    if (root) showCopied(root, copied)
  })

  /**
   * Media inside a table, list or quote stays in the prose (cutting it out would break the
   * markdown around it), so it is mounted where the sanitiser left it.
   */
  function mountInlineMedia(container: HTMLElement) {
    const targets = container.querySelectorAll<HTMLElement>(
      `img[${INLINE_MEDIA_ATTR}], a[href]`,
    )
    return Array.from(targets).flatMap((element) => {
      if (inReplyBlock(element)) return []
      const isImage = element instanceof HTMLImageElement
      const source = isImage
        ? element.getAttribute(INLINE_MEDIA_ATTR)
        : element.getAttribute('href')
      if (!source || !mediaKindForSource(source)) return []
      const alt = isImage ? element.getAttribute('alt') : element.textContent
      const host = document.createElement('span')
      host.className = 'reply-inline-media'
      markReplyBlock(host)
      element.replaceWith(host)
      return [
        mount(ThreadMedia, {
          target: host,
          props: { source, alt: alt?.trim() ?? '', workdir, asOfMs },
        }),
      ]
    })
  }

  function handleClick(event: MouseEvent) {
    if (copyClicked(event, clipboard)) return
    const file = fileRefAt(event.target)
    if (file && revealFile) {
      event.preventDefault()
      revealFile(file.path, file.line)
      return
    }
    openClickedLink(event)
  }
</script>

<div
  bind:this={root}
  class="agent-markdown"
  onclick={handleClick}
  role="presentation"
>
  {#each parts as part, index (index)}
    {#if part.kind === 'html'}
      {@html part.html}
    {:else}
      <div class="reply-block" {...REPLY_BLOCK}>
        {#if part.kind === 'media'}
          <ThreadMedia source={part.source} alt={part.alt} {workdir} {asOfMs} />
        {:else if part.kind === 'compare'}
          <MediaCompare
            before={part.before}
            after={part.after}
            {workdir}
            {asOfMs}
          />
        {:else}
          <ReplyBlock block={part.block} {workdir} {revealFile} />
        {/if}
      </div>
    {/if}
  {/each}
</div>
