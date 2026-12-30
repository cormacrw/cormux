<script lang="ts">
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Switch } from '$lib/components/ui/switch'
  import { toastCoreError } from '$lib/feedback/wire-feedback'
  import { formatRelativeAge } from '$lib/format/relative-time'
  import { commands, type RemotePairing } from '$lib/ipc/bindings'
  import { refreshSnapshot } from '$lib/core/sync'
  import { updateSettings } from '$lib/settings/actions'
  import SettingsPanel from '$lib/settings/components/SettingsPanel.svelte'
  import SettingsRow from '$lib/settings/components/SettingsRow.svelte'
  import { settings } from '$lib/settings/store.svelte'
  import { cn } from '$lib/utils'
  import PairPhoneDialog from './PairPhoneDialog.svelte'
  import { powerDetail, stateDetail, stateLabel } from './describe'
  import { remote } from './store.svelte'

  // Follow the saved settings, and hold edits until they're committed.
  let portDraft = $derived(String(settings.values.remotePort))
  let floorDraft = $derived(String(settings.values.remoteBatteryFloor))
  let pairing = $state<RemotePairing | null>(null)

  const on = $derived(settings.values.remoteEnabled)
  const status = $derived(remote.status)
  const label = $derived(stateLabel(status))

  // The phone that scanned the code is paired: the code is spent.
  let pairedCount = $state(0)
  $effect(() => {
    const count = status.devices.length
    if (pairing && count > pairedCount) pairing = null
    pairedCount = count
  })

  function commitPort() {
    const port = Number(portDraft)
    if (!Number.isInteger(port) || port === settings.values.remotePort) {
      portDraft = String(settings.values.remotePort)
      return
    }
    void updateSettings({ remotePort: port }).then(() => {
      portDraft = String(settings.values.remotePort)
    })
  }

  function commitFloor() {
    const floor = Number(floorDraft)
    if (
      !Number.isInteger(floor) ||
      floor === settings.values.remoteBatteryFloor
    ) {
      floorDraft = String(settings.values.remoteBatteryFloor)
      return
    }
    void updateSettings({ remoteBatteryFloor: floor }).then(() => {
      floorDraft = String(settings.values.remoteBatteryFloor)
    })
  }

  async function pair() {
    const result = await commands.remoteBeginPairing()
    if (result.status === 'error') toastCoreError(result.error)
    else pairing = result.data
  }

  async function revoke(deviceId: string) {
    const result = await commands.remoteRevokeDevice(deviceId)
    if (result.status === 'error') toastCoreError(result.error)
    await refreshSnapshot()
  }
</script>

<SettingsPanel data-od-id="settings-remote">
  <SettingsRow
    title="Remote runner"
    description="Lets the Cormux phone app reach this Mac over your Tailscale network. While it's on, closing the window leaves Cormux running in the menu bar, so agents keep working."
  >
    {#snippet control()}
      <Switch
        bind:checked={
          () => on, (next) => void updateSettings({ remoteEnabled: next })
        }
        aria-label="Remote runner"
        data-od-id="settings-remote-enabled"
      />
    {/snippet}
  </SettingsRow>

  {#if on}
    <SettingsRow title="Status" description={stateDetail(status)}>
      {#snippet control()}
        <span
          class="flex items-center gap-2 text-xs font-medium"
          data-od-id="settings-remote-status"
        >
          <span
            class={cn(
              'size-2 rounded-full',
              label.tone === 'ok' && 'bg-success',
              label.tone === 'waiting' && 'bg-warning',
              label.tone === 'bad' && 'bg-destructive',
            )}
          ></span>
          {label.label}
        </span>
      {/snippet}
    </SettingsRow>
  {/if}

  <SettingsRow
    title="Port"
    description="The port the runner listens on. A paired phone has to be given the new one after it changes."
    controlId="settings-remote-port"
  >
    {#snippet control()}
      <Input
        id="settings-remote-port"
        class="w-[110px] tabular-nums"
        inputmode="numeric"
        bind:value={portDraft}
        spellcheck={false}
        onchange={commitPort}
      />
    {/snippet}
  </SettingsRow>

  <SettingsRow
    title="Keep this Mac awake"
    description={on && settings.values.remoteKeepAwake
      ? `Stops this Mac going to sleep on its own while the runner is on. Closing the lid still puts it to sleep. ${powerDetail(status.power, settings.values.remoteBatteryFloor)}`
      : 'Stops this Mac going to sleep on its own while the runner is on. Closing the lid still puts it to sleep.'}
  >
    {#snippet control()}
      <Switch
        bind:checked={
          () => settings.values.remoteKeepAwake,
          (next) => void updateSettings({ remoteKeepAwake: next })
        }
        aria-label="Keep this Mac awake"
        data-od-id="settings-remote-keep-awake"
      />
    {/snippet}
  </SettingsRow>

  {#if settings.values.remoteKeepAwake}
    <SettingsRow
      title="Battery floor"
      description="On battery, this Mac is only kept awake above this level. Plugged in, it always is."
      controlId="settings-remote-floor"
    >
      {#snippet control()}
        <span class="flex items-center gap-1.5 text-sm">
          <Input
            id="settings-remote-floor"
            class="w-[72px] tabular-nums"
            inputmode="numeric"
            bind:value={floorDraft}
            spellcheck={false}
            onchange={commitFloor}
          />
          %
        </span>
      {/snippet}
    </SettingsRow>
  {/if}

  <SettingsRow
    title="Paired phones"
    description={status.devices.length === 0
      ? 'No phone is paired. Only a paired phone can connect.'
      : 'Only these can connect. Removing one disconnects it at once.'}
  >
    {#snippet control()}
      <Button
        variant="outline"
        disabled={status.state !== 'listening'}
        onclick={() => void pair()}
        data-od-id="settings-remote-pair"
      >
        Pair a phone
      </Button>
    {/snippet}
  </SettingsRow>

  {#each status.devices as device (device.id)}
    <SettingsRow
      title={device.name}
      description={device.lastSeenAt == null
        ? `Paired ${formatRelativeAge(device.pairedAt, Date.now())}`
        : `Paired ${formatRelativeAge(device.pairedAt, Date.now())} · last connected ${formatRelativeAge(device.lastSeenAt, Date.now())}`}
      class="pl-8"
    >
      {#snippet control()}
        <Button
          variant="ghost"
          aria-label="Remove {device.name}"
          onclick={() => void revoke(device.id)}
        >
          Remove
        </Button>
      {/snippet}
    </SettingsRow>
  {/each}
</SettingsPanel>

<PairPhoneDialog bind:pairing />
