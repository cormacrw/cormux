<script lang="ts">
  import { tick, type Snippet } from 'svelte'
  import { cn } from '$lib/utils'

  /**
   * Text that turns into a field where it sits when clicked, like a Jira title. Enter or leaving
   * the field saves, Escape puts the old value back. `onSave` resolves to whether the value was
   * taken: a refused one stays in the field to fix.
   */
  let {
    value,
    label,
    onSave,
    disabled = false,
    disabledReason,
    class: className,
    inputClass,
    icon,
    ref = $bindable(),
  }: {
    value: string
    /** What the value is, e.g. "Workspace name". */
    label: string
    onSave: (next: string) => Promise<boolean>
    disabled?: boolean
    disabledReason?: string | null
    /** Type styles, shared by the text and the field so editing doesn't shift anything. */
    class?: string
    inputClass?: string
    /** Shown before the text, inside its hover highlight and its field. */
    icon?: Snippet
    ref?: HTMLButtonElement | undefined
  } = $props()

  let editing = $state(false)
  let draft = $state('')
  let saving = $state(false)
  let inputEl = $state<HTMLInputElement | null>(null)

  async function start() {
    if (disabled) return
    draft = value
    editing = true
    await tick()
    inputEl?.focus()
    inputEl?.select()
  }

  async function finish(save: boolean) {
    if (!editing || saving) return
    const next = draft.trim()
    if (!save || !next || next === value) {
      editing = false
      return
    }
    saving = true
    const taken = await onSave(next)
    saving = false
    if (taken) {
      editing = false
      await tick()
      ref?.focus()
    } else {
      inputEl?.focus()
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault()
      void finish(true)
    } else if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      void finish(false).then(() => ref?.focus())
    }
  }
</script>

{#if editing}
  <span
    class={cn(
      'inline-flex min-w-0 max-w-full items-center gap-1 rounded-md bg-background px-1.5 ring-2 ring-ring/60',
      className,
    )}
  >
    {@render icon?.()}
    <!-- The sizer shares the field's grid cell so the field grows with what's typed. -->
    <span class="inline-grid min-w-0">
      <span
        aria-hidden="true"
        class="invisible col-start-1 row-start-1 truncate whitespace-pre"
        >{draft || ' '}&nbsp;</span
      >
      <input
        bind:this={inputEl}
        bind:value={draft}
        aria-label={label}
        disabled={saving}
        spellcheck="false"
        autocomplete="off"
        class={cn(
          'col-start-1 row-start-1 w-full min-w-0 bg-transparent text-foreground outline-none disabled:opacity-70',
          inputClass,
        )}
        onkeydown={onKeydown}
        onblur={() => void finish(true)}
      />
    </span>
  </span>
{:else}
  <button
    bind:this={ref}
    type="button"
    {disabled}
    title={disabled
      ? (disabledReason ?? undefined)
      : `Click to rename (${label.toLowerCase()})`}
    class={cn(
      'flex min-w-0 max-w-full items-center gap-1 rounded-md px-1.5 text-left outline-none transition-colors',
      'enabled:cursor-text enabled:hover:bg-foreground/10 focus-visible:ring-2 focus-visible:ring-ring/60',
      'disabled:cursor-default',
      className,
    )}
    onclick={() => void start()}
  >
    {@render icon?.()}
    <span class="truncate">{value}</span>
  </button>
{/if}
