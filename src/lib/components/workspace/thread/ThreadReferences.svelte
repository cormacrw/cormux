<!--
  @component
  One card of what a thread's work is tied to, beside the conversation. The panel shows two: the
  references, the PRs, tickets and docs its agent pinned with `attach_entity`, and below them the
  related threads, the one that started it and the ones it started.
-->
<script lang="ts">
  import { fly } from 'svelte/transition'
  import { openExternal } from '$lib/feedback/open-external'
  import type { Component } from 'svelte'
  import type { EntityRow } from '$lib/ipc/bindings'
  import { motionMs } from '$lib/motion'
  import { openWorkspaceThread } from '$lib/nav/open'
  import { entityLook, type EntityKind } from '$lib/thread/entities'
  import type { ThreadLink } from '$lib/thread/thread-links'
  import CornerDownRight from '@lucide/svelte/icons/corner-down-right'
  import CornerLeftUp from '@lucide/svelte/icons/corner-left-up'
  import CircleDot from '@lucide/svelte/icons/circle-dot'
  import FileText from '@lucide/svelte/icons/file-text'
  import GitPullRequest from '@lucide/svelte/icons/git-pull-request'
  import Link from '@lucide/svelte/icons/link'
  import Ticket from '@lucide/svelte/icons/ticket'

  let {
    heading,
    threads = [],
    entities = [],
    odId,
  }: {
    heading: string
    threads?: ThreadLink[]
    entities?: EntityRow[]
    odId: string
  } = $props()

  const headingId = $props.id()

  const TONE: Record<ThreadLink['tone'], string> = {
    quiet: 'bg-muted-foreground/40',
    working: 'animate-pulse bg-primary',
    attention: 'bg-warning',
    failed: 'bg-destructive',
  }

  const ICONS: Record<EntityKind, Component> = {
    pullRequest: GitPullRequest,
    issue: CircleDot,
    ticket: Ticket,
    doc: FileText,
    link: Link,
  }

  function open(event: MouseEvent, url: string) {
    event.preventDefault()
    void openExternal(url)
  }
</script>

<aside
  class="thread-references glass-pane flex max-h-full min-h-0 flex-col overflow-hidden rounded-[18px]"
  aria-labelledby={headingId}
  data-od-id={odId}
>
  <h2
    id={headingId}
    class="flex items-center justify-between px-3.5 pt-3 pb-1.5 text-[11px] font-medium tracking-wide text-muted-foreground uppercase"
  >
    {heading}
    <span class="tabular-nums">{threads.length + entities.length}</span>
  </h2>
  <ul class="min-h-0 overflow-y-auto px-1.5 pb-1.5">
    {#each threads as link (link.threadId)}
      <!-- The arrow is the lineage: up to the thread that started this one, down to one it started. -->
      {@const Arrow =
        link.direction === 'starter' ? CornerLeftUp : CornerDownRight}
      <li in:fly={{ y: 4, duration: motionMs(180) }}>
        <button
          type="button"
          class="group flex w-full items-start gap-2.5 rounded-[10px] px-2 py-1.5 text-left hover:bg-foreground/5 focus-visible:bg-foreground/5 focus-visible:outline-none"
          title="Open this thread"
          data-od-id="thread-reference"
          data-direction={link.direction}
          data-tone={link.tone}
          onclick={() => openWorkspaceThread(link.workspaceId, link.threadId)}
        >
          <Arrow
            class="mt-0.5 size-3.5 shrink-0 text-muted-foreground group-hover:text-foreground"
            aria-hidden="true"
          />
          <span class="min-w-0 flex-1">
            <span
              class="line-clamp-2 text-[13px] leading-snug font-medium text-foreground/90"
              >{link.title}</span
            >
            <span
              class="flex min-w-0 items-center gap-1.5 text-[11px] text-muted-foreground"
            >
              <!-- Most are sub-threads, so only the others say how they're tied. -->
              <span class="truncate"
                >{link.subThread
                  ? link.status
                  : `${link.relation} · ${link.status}`}</span
              >
              <span
                class={['size-1.5 shrink-0 rounded-full', TONE[link.tone]]}
                aria-hidden="true"
              ></span>
            </span>
          </span>
        </button>
      </li>
    {/each}
    {#each entities as entity (entity.id)}
      {@const look = entityLook(entity.url)}
      {@const Icon = ICONS[look.kind]}
      <li in:fly={{ y: 4, duration: motionMs(180) }}>
        <a
          href={entity.url}
          title={entity.url}
          class="group flex items-start gap-2.5 rounded-[10px] px-2 py-1.5 hover:bg-foreground/5 focus-visible:bg-foreground/5 focus-visible:outline-none"
          onclick={(event) => open(event, entity.url)}
        >
          <Icon
            class="mt-0.5 size-3.5 shrink-0 text-muted-foreground group-hover:text-foreground"
            aria-hidden="true"
          />
          <span class="min-w-0">
            <span
              class="line-clamp-2 text-[13px] leading-snug font-medium text-foreground/90"
              >{entity.name}</span
            >
            <span class="block truncate text-[11px] text-muted-foreground"
              >{look.source}</span
            >
          </span>
        </a>
      </li>
    {/each}
  </ul>
</aside>
