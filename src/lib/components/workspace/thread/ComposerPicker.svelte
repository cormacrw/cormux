<!--
  A picker in the prompt bar: a button that opens a short menu of radio choices above it, with
  the current pick focused for the arrow keys. Closing it hands focus back to the prompt.
-->
<script lang="ts">
  import type { Snippet } from 'svelte'
  import { Button } from '$lib/components/ui/button'
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu'
  import { focusPromptAfterPicker } from '$lib/keyboard/focus-home'
  import { keyboardLayers } from '$lib/keyboard/layers.svelte'
  import { cn } from '$lib/utils'

  let {
    open = $bindable(false),
    trigger = $bindable(null),
    label,
    value,
    onPick,
    focusFirstWhenUnpicked = false,
    class: className,
    face,
    children,
    ...buttonProps
  }: {
    /** The rest go on the button. */
    id?: string
    title?: string
    'aria-label'?: string
    'data-od-id'?: string
    open?: boolean
    /** The picker's button. */
    trigger?: HTMLElement | null
    /** The menu's heading. */
    label: string
    /** The radio item that's checked. */
    value: string
    onPick: (value: string) => void
    /** With nothing checked, the arrow keys start from the first choice instead of nowhere. */
    focusFirstWhenUnpicked?: boolean
    class?: string
    /** What the button shows. */
    face: Snippet
    /** The choices: `DropdownMenu.RadioItem`s. */
    children: Snippet
  } = $props()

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
  <DropdownMenu.Trigger bind:ref={trigger}>
    {#snippet child({ props })}
      <Button
        {...props}
        type="button"
        variant="ghost"
        size="xs"
        class={cn('text-muted-foreground', className)}
        {...buttonProps}
      >
        {@render face()}
      </Button>
    {/snippet}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content
    bind:ref={content}
    align="start"
    side="top"
    class="w-44"
    onOpenAutoFocus={(event) => {
      // Start the arrow keys from the current pick. bits-ui remounts the focus scope a frame
      // after opening and runs this again; by then the arrow keys may have moved on.
      event.preventDefault()
      if (content?.contains(document.activeElement)) return
      const picked =
        content?.querySelector<HTMLElement>('[aria-checked="true"]') ??
        (focusFirstWhenUnpicked
          ? content?.querySelector<HTMLElement>('[role="menuitemradio"]')
          : null)
      picked?.focus()
    }}
    onCloseAutoFocus={(event) => {
      // Back to the prompt rather than the picker's button.
      event.preventDefault()
      focusPromptAfterPicker()
    }}
  >
    <DropdownMenu.Label class="text-xs text-muted-foreground">
      {label}
    </DropdownMenu.Label>
    <DropdownMenu.RadioGroup bind:value={() => value, onPick}>
      {@render children()}
    </DropdownMenu.RadioGroup>
  </DropdownMenu.Content>
</DropdownMenu.Root>
