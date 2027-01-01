<script lang="ts">
  import SettingsSwitchRow from '$lib/settings/components/SettingsSwitchRow.svelte'
  import SettingsPanel from '$lib/settings/components/SettingsPanel.svelte'
</script>

<SettingsPanel data-od-id="settings-experimental-group">
  <SettingsSwitchRow
    title="References"
    description="Agents pin the PRs, tickets and docs they work on to a panel beside the thread. The panel switches at once; an agent that's already running keeps or lacks the tool until its next session."
    setting="experimentalReferences"
    data-od-id="settings-experimental-references"
  />
</SettingsPanel>
