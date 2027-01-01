<script lang="ts">
  import { Button } from '$lib/components/ui/button'
  import * as Dialog from '$lib/components/ui/dialog'
  import type { RemotePairing } from '$lib/ipc/bindings'
  import { qrPath } from './describe'

  let {
    pairing = $bindable(null as RemotePairing | null),
  }: {
    pairing?: RemotePairing | null
  } = $props()

  /** Blank modules around the code, which a scanner needs to find it. */
  const QUIET = 4

  const size = $derived((pairing?.qr.length ?? 0) + QUIET * 2)
  const path = $derived(pairing ? qrPath(pairing.qr) : '')
</script>

<Dialog.Root
  open={pairing != null}
  onOpenChange={(next) => {
    if (!next) pairing = null
  }}
>
  <Dialog.Content class="sm:max-w-sm" data-od-id="remote-pairing">
    <Dialog.Header>
      <Dialog.Title>Pair a phone</Dialog.Title>
      <Dialog.Description>
        Scan this with the Cormux app on a phone that's on your Tailscale
        network. The code works once, for the next ten minutes.
      </Dialog.Description>
    </Dialog.Header>
    {#if pairing}
      <!-- Black on white whatever the theme: a scanner needs the contrast. -->
      <svg
        class="mx-auto w-56 rounded-xl"
        viewBox="{-QUIET} {-QUIET} {size} {size}"
        role="img"
        aria-label="Pairing QR code"
        shape-rendering="crispEdges"
      >
        <rect x={-QUIET} y={-QUIET} width={size} height={size} fill="#fff" />
        <path d={path} fill="#000" />
      </svg>
    {/if}
    <Dialog.Footer>
      <Button size="xl" variant="ghost" onclick={() => (pairing = null)}>
        Done
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
