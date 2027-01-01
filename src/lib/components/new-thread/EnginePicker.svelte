<!--
  The new thread page's engine picker: which agent CLI the thread will run on, out of the ones
  installed on this Mac. A thread keeps the engine it starts on.
-->
<script lang="ts">
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu'
  import ComposerPicker from '$lib/components/workspace/thread/ComposerPicker.svelte'
  import EngineIcon from '$lib/engine/EngineIcon.svelte'
  import { engineDisplayName } from '$lib/engine/engines'
  import type { EngineKind } from '$lib/ipc/bindings'
  import ChevronDown from '@lucide/svelte/icons/chevron-down'

  let {
    engine,
    engines,
    onPick,
  }: {
    engine: EngineKind
    engines: EngineKind[]
    onPick: (next: EngineKind) => void
  } = $props()
</script>

<ComposerPicker
  label="Agent"
  value={engine}
  onPick={(value) => onPick(value as EngineKind)}
  aria-label={`Agent: ${engineDisplayName(engine)}`}
  title="The agent this thread runs on"
  data-od-id="new-thread-engine"
>
  {#snippet face()}
    <EngineIcon kind={engine} />
    {engineDisplayName(engine)}
    <ChevronDown class="size-3" aria-hidden="true" />
  {/snippet}
  {#each engines as kind (kind)}
    <DropdownMenu.RadioItem value={kind}>
      <EngineIcon {kind} />
      {engineDisplayName(kind)}
    </DropdownMenu.RadioItem>
  {/each}
</ComposerPicker>
