<script lang="ts">
  import { untrack } from 'svelte'
  import JsonTree from './JsonTree.svelte'

  let {
    value,
    name,
    depth = 0,
  }: { value: unknown; name?: string; depth?: number } = $props()

  const isBranch = $derived(typeof value === 'object' && value !== null)
  const entries = $derived(
    isBranch ? Object.entries(value as Record<string, unknown>) : [],
  )
  const brackets = $derived(Array.isArray(value) ? '[ ]' : '{ }')
  // A closed branch draws nothing inside until it's opened: a big payload's deep levels were
  // all drawn, hidden, with the rest.
  let open = $state(untrack(() => depth < 2))

  const tone = $derived(
    typeof value === 'string'
      ? 'text-(--syntax-string)'
      : typeof value === 'object'
        ? 'text-muted-foreground'
        : 'text-(--syntax-constant)',
  )
</script>

{#if isBranch && entries.length}
  <details
    {open}
    class="json-branch"
    ontoggle={(event) => (open = event.currentTarget.open)}
  >
    <summary class="cursor-pointer select-none">
      {#if name !== undefined}<span class="text-(--syntax-entity)">{name}</span
        >:{/if}
      <span class="text-muted-foreground">{brackets} {entries.length}</span>
    </summary>
    {#if open}
      <div class="ml-3 border-l border-border pl-3">
        {#each entries as [key, child] (key)}
          <JsonTree value={child} name={key} depth={depth + 1} />
        {/each}
      </div>
    {/if}
  </details>
{:else}
  <div class="break-all">
    {#if name !== undefined}<span class="text-(--syntax-entity)">{name}</span
      >:{/if}
    <span class={tone}>{isBranch ? brackets : JSON.stringify(value)}</span>
  </div>
{/if}
