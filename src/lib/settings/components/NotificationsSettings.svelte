<script lang="ts">
  import SettingsSwitchRow from '$lib/settings/components/SettingsSwitchRow.svelte'
  import SettingsPanel from '$lib/settings/components/SettingsPanel.svelte'
</script>

<SettingsPanel data-od-id="settings-notifications">
  <SettingsSwitchRow
    title="Approval requests"
    description="Desktop notification when an agent needs approval while Cormux is in the background"
    setting="notifyApprovals"
  />

  <SettingsSwitchRow
    title="Finished reviews"
    description="Desktop notification when a review workspace finishes with findings"
    setting="notifyReviewFinished"
  />
</SettingsPanel>
