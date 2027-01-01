<script lang="ts" module>
  import { LruCache } from '$lib/memo'

  // A virtual list unmounts rows off screen; coming back shouldn't change height.
  const heights = new LruCache<string, number>(50)

  const MIN_HEIGHT = 24
  /** Taller content scrolls inside its frame. */
  const MAX_HEIGHT = 720

  /** The reply's type where the preview sits, for a fragment to match. */
  function themeAt(element: HTMLElement | undefined): PreviewTheme {
    const style = getComputedStyle(element ?? document.body)
    return {
      dark: document.documentElement.classList.contains('dark'),
      font: style.fontFamily,
      size: style.fontSize,
      color: style.color,
    }
  }
</script>

<script lang="ts">
  import Check from '@lucide/svelte/icons/check'
  import Code from '@lucide/svelte/icons/code'
  import Copy from '@lucide/svelte/icons/copy'
  import Eye from '@lucide/svelte/icons/eye'
  import { onDestroy, untrack } from 'svelte'
  import { commands } from '$lib/ipc'
  import { CopyFeedback } from '$lib/primitives/copy-feedback.svelte'
  import {
    FRAGMENT_BLEED,
    PREVIEW_HEIGHT,
    previewDocument,
    type PreviewTheme,
  } from '$lib/thread/reply/blocks/html-preview'

  let { data: code }: { data: string } = $props()

  let root = $state<HTMLElement>()
  let frame = $state<HTMLIFrameElement>()
  let url = $state<string | null>(null)
  let failed = $state(false)
  let showCode = $state(false)

  // Read once mounted, where the reply's type is known. Like a Mermaid diagram, a preview picks
  // up a theme change the next time it mounts.
  const page = $derived(root ? previewDocument(code, themeAt(root)) : null)
  let height = $state(untrack(() => heights.get(code) ?? MIN_HEIGHT * 2))

  const clipboard = new CopyFeedback()
  onDestroy(() => clipboard.dispose())

  // The core serves the document on a scheme of its own: the app's CSP would follow it into a
  // srcdoc frame and block its scripts.
  $effect(() => {
    const html = page?.html
    if (!html) return
    let stale = false
    commands
      .htmlPreviewUrl(html)
      .then((served) => {
        if (!stale) url = served
      })
      .catch((error: unknown) => {
        console.warn('could not serve the html preview', error)
        if (!stale) failed = true
      })
    return () => {
      stale = true
    }
  })

  function onMessage(event: MessageEvent) {
    if (!frame || event.source !== frame.contentWindow) return
    const reported = (event.data as Record<string, unknown> | null)?.[
      PREVIEW_HEIGHT
    ]
    if (typeof reported !== 'number' || !Number.isFinite(reported)) return
    height = Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, reported))
    heights.set(code, height)
  }
</script>

<svelte:window onmessage={onMessage} />

{#if failed}
  <pre><code>{code}</code></pre>
{:else}
  <figure
    bind:this={root}
    class="reply-html-preview"
    class:reply-html-preview-page={page && !page.fragment}
    style:--preview-bleed="{FRAGMENT_BLEED}px"
    data-od-id="reply-html-preview"
  >
    <div class="reply-html-preview-tools">
      <button
        type="button"
        aria-label={showCode ? 'Show preview' : 'Show code'}
        title={showCode ? 'Show preview' : 'Show code'}
        aria-pressed={showCode}
        onclick={() => (showCode = !showCode)}
      >
        {#if showCode}<Eye class="size-3.5" />{:else}<Code
            class="size-3.5"
          />{/if}
      </button>
      <button
        type="button"
        aria-label="Copy code"
        title="Copy code"
        onclick={() => void clipboard.copy(code, 'preview')}
      >
        {#if clipboard.copied}<Check class="size-3.5" />{:else}<Copy
            class="size-3.5"
          />{/if}
      </button>
    </div>
    {#if showCode}
      <pre><code>{code}</code></pre>
    {/if}
    <!-- Kept loaded behind the code, so switching back doesn't restart its scripts. No
         allow-same-origin: the document must not share an origin with anything. -->
    {#if url}
      <iframe
        bind:this={frame}
        src={url}
        title="HTML preview"
        sandbox="allow-scripts"
        referrerpolicy="no-referrer"
        hidden={showCode}
        style:height="{height}px"
      ></iframe>
    {:else if !showCode}
      <div style:height="{height}px"></div>
    {/if}
  </figure>
{/if}
