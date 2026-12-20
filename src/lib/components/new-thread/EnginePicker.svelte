<!--
  The new thread page's engine picker: which agent CLI the thread will run on, out of the ones
  installed on this Mac. A thread keeps the engine it starts on.
-->
<script lang="ts">
  import { Button } from '$lib/components/ui/button'
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu'
  import EngineIcon from '$lib/engine/EngineIcon.svelte'
  import { engineDisplayName } from '$lib/engine/engines'
  import type { EngineKind } from '$lib/ipc/bindings'
  import { focusPromptAfterPicker } from '$lib/keyboard/focus-home'
  import { keyboardLayers } from '$lib/keyboard/layers.svelte'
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

  let open = $state(false)
  let content = $state<HTMLElement | null>(null)

  // Opening one picker from the keyboard closes the other.
  $effect(() => {
    if (!open) return
    const handle = {
      close: () => (open = false),
      restoreFocus: focusPromptAfterPicker,
    }
    keyboardLayers.claimPopover(handle)
    return () => keyboardLayers.releasePopover(handle)
  })
</script>

<DropdownMenu.Root bind:open>
  <DropdownMenu.Trigger>
    {#snippet child({ props })}
      <Button
        {...props}
        type="button"
        variant="ghost"
        size="xs"
        class="text-muted-foreground"
        aria-label={`Agent: ${engineDisplayName(engine)}`}
        title="The agent this thread runs on"
        data-od-id="new-thread-engine"
      >
        <EngineIcon kind={engine} />
        {engineDisplayName(engine)}
        <ChevronDown class="size-3" aria-hidden="true" />
      </Button>
    {/snippet}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content
    bind:ref={content}
    align="start"
    side="top"
    class="w-44"
    onOpenAutoFocus={(event) => {
      // Start the arrow keys from the current pick.
      event.preventDefault()
      if (content?.contains(document.activeElement)) return
      content?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus()
    }}
    onCloseAutoFocus={(event) => {
      // Back to the prompt rather than the picker's button.
      event.preventDefault()
      focusPromptAfterPicker()
    }}
  >
    <DropdownMenu.Label class="text-xs text-muted-foreground">
      Agent
    </DropdownMenu.Label>
    <DropdownMenu.RadioGroup
      bind:value={() => engine, (value) => onPick(value as EngineKind)}
    >
      {#each engines as kind (kind)}
        <DropdownMenu.RadioItem value={kind}>
          <EngineIcon {kind} />
          {engineDisplayName(kind)}
        </DropdownMenu.RadioItem>
      {/each}
    </DropdownMenu.RadioGroup>
  </DropdownMenu.Content>
</DropdownMenu.Root>
