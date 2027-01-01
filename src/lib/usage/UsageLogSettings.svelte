<script lang="ts">
  import { save } from '@tauri-apps/plugin-dialog'
  import { onMount } from 'svelte'
  import { Button } from '$lib/components/ui/button'
  import { showToast } from '$lib/feedback/show-toast'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { commands, type UsageSummary } from '$lib/ipc/bindings'
  import SettingsPanel from '$lib/settings/components/SettingsPanel.svelte'
  import SettingsRow from '$lib/settings/components/SettingsRow.svelte'
  import { describeUsageLog, usageExportName } from './usage-log'

  let summary = $state<UsageSummary | null>(null)
  let exporting = $state(false)

  async function load() {
    const result = await commands.usageSummary()
    if (result.status === 'error') toastCoreError(result.error)
    else summary = result.data
  }

  onMount(() => {
    void load()
  })

  async function exportLog() {
    const path = await save({
      title: 'Export usage',
      defaultPath: usageExportName(summary?.deviceId ?? '', new Date()),
      filters: [{ name: 'JSON Lines', extensions: ['jsonl'] }],
    })
    if (!path) return
    exporting = true
    const result = await commands.exportUsage(path, null)
    exporting = false
    if (result.status === 'error') {
      toastCoreError(result.error, "Couldn't export usage")
      return
    }
    const n = result.data
    showToast({
      tone: 'ok',
      parts: [
        {
          type: 'text',
          value: `Exported ${n.toLocaleString('en-US')} ${n === 1 ? 'event' : 'events'} to `,
        },
        { type: 'code', value: path.split('/').pop() ?? path },
      ],
    })
    void load()
  }
</script>

<SettingsPanel data-od-id="settings-usage">
  <SettingsRow
    title="Usage log"
    description="Cormux records on this Mac how you use it: each turn's engine, model, effort, tokens, cost and timing, the kinds of tools it called, threads created and deleted, and approvals. It never records prompts, replies, file paths, commands or tool arguments."
  >
    {#snippet control()}
      <p
        class="max-w-56 text-right text-xs text-muted-foreground tabular-nums"
        data-od-id="settings-usage-summary"
      >
        {summary ? describeUsageLog(summary) : 'Loading…'}
      </p>
    {/snippet}
  </SettingsRow>
  <SettingsRow
    title="Export"
    description="Every event as JSON Lines, one a line, each stamped with this Mac's name and install id so exports from several Macs can be joined."
  >
    {#snippet control()}
      <Button
        variant="outline"
        size="sm"
        disabled={exporting || !summary || summary.events === 0}
        onclick={() => void exportLog()}
        data-od-id="settings-usage-export"
      >
        {exporting ? 'Exporting…' : 'Export…'}
      </Button>
    {/snippet}
  </SettingsRow>
</SettingsPanel>
