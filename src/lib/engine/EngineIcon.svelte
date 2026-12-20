<!-- An engine's product mark, beside its name. Decorative: the name is always next to it. -->
<script lang="ts">
  import type { EngineKind } from '$lib/ipc/bindings'
  import { cn } from '$lib/utils'
  import antigravity from './icons/antigravity.svg'
  import claude from './icons/claude.svg'
  import codex from './icons/codex.svg'

  const ICONS: Record<EngineKind, string> = { claude, codex, antigravity }

  let { kind, class: className }: { kind: EngineKind; class?: string } =
    $props()
</script>

<img
  src={ICONS[kind]}
  alt=""
  aria-hidden="true"
  draggable="false"
  class={cn('size-3.5 shrink-0', className)}
/>
