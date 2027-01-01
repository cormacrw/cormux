<script lang="ts">
  import { untrack } from 'svelte'
  import { mathNow, renderMath } from '$lib/thread/render-math'

  let { data: tex }: { data: string } = $props()

  // Typeset from the start once KaTeX has loaded, so the block never changes height as it draws.
  let html = $state<string | null>(untrack(() => mathNow(tex, true)))

  $effect(() => {
    const source = tex
    const now = mathNow(source, true)
    if (now !== null) {
      html = now
      return
    }
    let stale = false
    void renderMath(source, true).then((rendered) => {
      if (!stale) html = rendered
    })
    return () => {
      stale = true
    }
  })
</script>

<div class="reply-math" data-od-id="reply-math">
  {#if html === null}
    <code>{tex}</code>
  {:else}
    {@html html}
  {/if}
</div>
