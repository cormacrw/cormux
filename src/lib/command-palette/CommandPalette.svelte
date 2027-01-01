<script lang="ts">
  import { tick } from 'svelte'
  import * as Command from '$lib/components/ui/command/index.js'
  import { Kbd } from '$lib/components/ui/kbd/index.js'
  import {
    filterCommands,
    groupFilteredCommands,
    idleCommandGroups,
    matchedReference,
  } from '$lib/command-palette/filter'
  import { buildPaletteCommands } from '$lib/command-palette/registry'
  import type { PaletteCommand, PaletteIcon } from '$lib/command-palette/types'
  import { palette } from '$lib/command-palette/store.svelte'
  import type { Component } from 'svelte'
  import Download from '@lucide/svelte/icons/download'
  import GitBranch from '@lucide/svelte/icons/git-branch'
  import MessageSquare from '@lucide/svelte/icons/message-square'
  import ChartColumn from '@lucide/svelte/icons/chart-column'
  import Play from '@lucide/svelte/icons/play'
  import RotateCw from '@lucide/svelte/icons/rotate-cw'
  import Search from '@lucide/svelte/icons/search'
  import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal'
  import Square from '@lucide/svelte/icons/square'

  const ICONS: Record<PaletteIcon, Component> = {
    findings: Search,
    pull: Download,
    restart: RotateCw,
    run: Play,
    settings: SlidersHorizontal,
    stop: Square,
    thread: MessageSquare,
    usage: ChartColumn,
    workspace: GitBranch,
  }

  let query = $state('')
  const allCommands = $derived(buildPaletteCommands())
  const filtered = $derived(filterCommands(allCommands, query))
  const grouped = $derived(
    query.trim()
      ? groupFilteredCommands(filtered)
      : idleCommandGroups(allCommands),
  )

  function onSelect(command: PaletteCommand) {
    // Closed first (product/features/02-command-palette-and-shortcuts.md), so the command runs with focus back where it was.
    palette.close()
    void tick().then(() => command.run())
  }

  $effect(() => {
    if (palette.isOpen) query = ''
  })
</script>

<Command.Dialog
  bind:open={palette.isOpen}
  shouldFilter={false}
  title="Command palette"
  description="Type a command or workspace name"
  class="glass-pop max-w-[600px] rounded-[16px]! sm:max-w-[600px]"
>
  <Command.Input
    bind:value={query}
    placeholder="Type a command or thread…"
    aria-controls="pal-list"
    aria-expanded={palette.isOpen}
  />
  <Command.List id="pal-list" class="max-h-[min(360px,50vh)]">
    {#if grouped.length === 0}
      <div
        class="px-3 py-6 text-center text-sm text-muted-foreground"
        role="presentation"
      >
        No commands match “{query.trim()}”
      </div>
    {:else}
      {#each grouped as { group, items } (group)}
        <Command.Group heading={group}>
          {#each items as command (command.id)}
            {@const Icon = command.icon && ICONS[command.icon]}
            {@const subtitle = matchedReference(command, query)}
            <Command.Item value={command.id} onSelect={() => onSelect(command)}>
              {#if Icon}
                <Icon class="text-muted-foreground" aria-hidden="true" />
              {:else}
                <!-- Holds the icon's place, so labels line up down the list. -->
                <span class="size-4 shrink-0" aria-hidden="true"></span>
              {/if}
              {#if subtitle}
                <span class="flex min-w-0 flex-1 flex-col">
                  <span class="truncate">{command.label}</span>
                  <span class="truncate text-xs text-muted-foreground/80">
                    {subtitle}
                  </span>
                </span>
              {:else}
                <span class="min-w-0 flex-1 truncate">{command.label}</span>
              {/if}
              {#if command.meta}
                <span
                  class="ml-auto max-w-[45%] truncate text-xs text-muted-foreground"
                >
                  {command.meta}
                </span>
              {/if}
              {#if command.kbd}
                <Command.Shortcut>{command.kbd}</Command.Shortcut>
              {/if}
            </Command.Item>
          {/each}
        </Command.Group>
      {/each}
    {/if}
  </Command.List>
  <div
    class="flex items-center justify-between border-t border-border/60 px-3 py-2 text-xs text-muted-foreground"
  >
    <span class="inline-flex items-center gap-1">
      <Kbd>↑</Kbd>
      <Kbd>↓</Kbd>
      navigate
    </span>
    <span class="inline-flex items-center gap-1">
      <Kbd>↵</Kbd>
      run
    </span>
  </div>
  <div class="absolute top-3 right-3 hidden sm:flex">
    <Kbd>Esc</Kbd>
  </div>
</Command.Dialog>
