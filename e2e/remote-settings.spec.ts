import { expect, test, type Page } from '@playwright/test'
import { setScenario } from './harness'

async function openRemote(page: Page) {
  // Screenshots are of the settled page, not of a scroll or a fade part-way.
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/')
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Remote', exact: true }).click()
  return page.locator('[data-od-id="settings-remote"]')
}

test('Turning the runner on shows where a phone reaches it, and pairs one by QR code', async ({
  page,
}) => {
  const remote = await openRemote(page)
  const pair = remote.getByRole('button', { name: 'Pair a phone' })
  await expect(
    remote.locator('[data-od-id="settings-remote-status"]'),
  ).toHaveCount(0)
  await expect(pair).toBeDisabled()

  await remote.getByRole('switch', { name: 'Remote runner' }).click()

  await expect(
    remote.locator('[data-od-id="settings-remote-status"]'),
  ).toHaveText('Listening')
  await expect(remote).toContainText('100.65.0.2:47600')
  await expect(remote).toContainText('On battery at 48%, and kept awake.')
  await page.screenshot({ path: 'e2e/output/remote-settings-on.png' })

  await pair.click()
  const dialog = page.getByRole('dialog', { name: 'Pair a phone' })
  await expect(
    dialog.getByRole('img', { name: 'Pairing QR code' }),
  ).toBeVisible()
  await page.screenshot({ path: 'e2e/output/remote-settings-pairing.png' })
  await dialog.getByRole('button', { name: 'Done' }).click()
  await expect(dialog).toBeHidden()
})

test('A paired phone is listed, and removing it takes it off the list', async ({
  page,
}) => {
  await setScenario(page, {
    remote: {
      devices: [
        {
          id: 'd1',
          name: "Cormac's iPhone",
          pairedAt: Date.now() - 3 * 60 * 60_000,
          lastSeenAt: Date.now() - 5 * 60_000,
        },
      ],
    },
  })
  const remote = await openRemote(page)
  await remote.getByRole('switch', { name: 'Remote runner' }).click()

  await expect(remote).toContainText("Cormac's iPhone")
  await expect(remote).toContainText('Paired 3h ago · last connected 5m ago')
  await page.screenshot({ path: 'e2e/output/remote-settings-paired.png' })

  await remote.getByRole('button', { name: "Remove Cormac's iPhone" }).click()
  await expect(remote).not.toContainText("Cormac's iPhone")
  await expect(remote).toContainText('No phone is paired')
})

test("A runner that can't listen says why, and can't pair", async ({
  page,
}) => {
  await setScenario(page, {
    remote: {
      state: 'failed',
      error: 'Port 47600 is already in use. Pick another in Settings.',
    },
  })
  const remote = await openRemote(page)
  await remote.getByRole('switch', { name: 'Remote runner' }).click()

  await expect(
    remote.locator('[data-od-id="settings-remote-status"]'),
  ).toHaveText("Can't listen")
  await expect(remote).toContainText('Port 47600 is already in use.')
  await expect(
    remote.getByRole('button', { name: 'Pair a phone' }),
  ).toBeDisabled()
})

test('The port is saved when it changes, and a refused one goes back', async ({
  page,
}) => {
  const remote = await openRemote(page)
  await remote.getByRole('switch', { name: 'Remote runner' }).click()
  const port = remote.getByLabel('Port')

  await port.fill('5151')
  await port.blur()
  await expect(remote).toContainText('100.65.0.2:5151')

  await port.fill('not a port')
  await port.blur()
  await expect(port).toHaveValue('5151')
})
