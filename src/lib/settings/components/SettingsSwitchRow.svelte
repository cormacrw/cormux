<!-- A settings row whose control is a switch for one on/off setting, saved as it's flipped. -->
<script lang="ts">
  import { Switch } from '$lib/components/ui/switch'
  import type { Settings } from '$lib/ipc/bindings'
  import { updateSettings } from '$lib/settings/actions'
  import { settings } from '$lib/settings/store.svelte'
  import SettingsRow from './SettingsRow.svelte'

  type Toggle = {
    [K in keyof Settings]: Settings[K] extends boolean ? K : never
  }[keyof Settings]

  let {
    title,
    description,
    setting,
    'data-od-id': odId,
  }: {
    title: string
    description: string
    setting: Toggle
    'data-od-id'?: string
  } = $props()
</script>

<SettingsRow {title} {description}>
  {#snippet control()}
    <Switch
      bind:checked={
        () => settings.values[setting],
        (next) => void updateSettings({ [setting]: next })
      }
      aria-label={title}
      data-od-id={odId}
    />
  {/snippet}
</SettingsRow>
