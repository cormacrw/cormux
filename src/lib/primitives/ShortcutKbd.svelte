<script lang="ts">
  import CommandIcon from '@lucide/svelte/icons/command'
  import { Kbd } from '$lib/components/ui/kbd'
  import { SHORTCUTS, type SingleKeyShortcutId } from '$lib/keyboard/shortcuts'

  let {
    id,
    class: className = 'gap-0.5',
    iconClass,
  }: { id: SingleKeyShortcutId; class?: string; iconClass?: string } = $props()
</script>

<Kbd class={className} aria-hidden="true"
  ><CommandIcon class={iconClass} />{SHORTCUTS[id].key.toUpperCase()}</Kbd
>
