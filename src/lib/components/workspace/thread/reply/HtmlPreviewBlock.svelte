<script lang="ts" module>
  import { LruCache } from '$lib/memo'

  // A virtual list unmounts rows off screen; coming back shouldn't change height.
  const heights = new LruCache<string, number>(50)

  const MIN_HEIGHT = 24
  /** Taller content scrolls inside its frame. */
  const MAX_HEIGHT = 720
</script>

<script lang="ts">
  import { untrack } from 'svelte'
  import { commands } from '$lib/ipc'
  import {
    PREVIEW_HEIGHT,
    previewDocument,
  } from '$lib/thread/reply/blocks/html-preview'

  let { data: code }: { data: string } = $props()

  const page = $derived(
    previewDocument(code, document.documentElement.classList.contains('dark')),
  )

  let frame = $state<HTMLIFrameElement>()
  let url = $state<string | null>(null)
  let failed = $state(false)
  let showCode = $state(false)
  let height = $state(untrack(() => heights.get(page.html) ?? 160))

  // The core serves the document on a scheme of its own: the app's CSP would follow it into a
  // srcdoc frame and block its scripts.
  $effect(() => {
    const html = page.html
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
    heights.set(page.html, height)
  }
</script>

<svelte:window onmessage={onMessage} />

{#if failed}
  <pre class="reply-html-preview-source"><code>{code}</code></pre>
{:else}
  <figure class="reply-card reply-html-preview" data-od-id="reply-html-preview">
    <figcaption class="reply-card-head">
      <span class="truncate font-medium text-foreground">HTML preview</span>
      <button
        type="button"
        class="ml-auto shrink-0 font-medium text-foreground/80 hover:text-foreground"
        aria-pressed={showCode}
        onclick={() => (showCode = !showCode)}
        >{showCode ? 'Preview' : 'Code'}</button
      >
    </figcaption>
    {#if showCode}
      <pre class="reply-html-preview-source"><code>{code}</code></pre>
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
        class:reply-html-preview-page={!page.fragment}
      ></iframe>
    {:else if !showCode}
      <div style:height="{height}px"></div>
    {/if}
  </figure>
{/if}
