import { expect, test, type Page } from '@playwright/test'
import { mkdirSync } from 'node:fs'

/** Pastes files made in the page: a gradient screenshot and a recording, into the composer. */
async function pasteScreenshotAndRecording(page: Page) {
  await page.locator('#composer-input').evaluate(async (input) => {
    const canvas = document.createElement('canvas')
    canvas.width = 480
    canvas.height = 300
    const context = canvas.getContext('2d')!
    const gradient = context.createLinearGradient(0, 0, 480, 300)
    gradient.addColorStop(0, '#f59e0b')
    gradient.addColorStop(1, '#6366f1')
    context.fillStyle = gradient
    context.fillRect(0, 0, 480, 300)
    context.fillStyle = '#ffffff'
    context.fillRect(60, 60, 200, 24)
    context.fillRect(60, 100, 320, 16)
    const png = await new Promise<Blob>((resolve) =>
      canvas.toBlob((blob) => resolve(blob!), 'image/png'),
    )
    const data = new DataTransfer()
    data.items.add(new File([png], 'layout.png', { type: 'image/png' }))
    data.items.add(
      new File([new Uint8Array([0, 0, 0, 24])], 'flow.mp4', {
        type: 'video/mp4',
      }),
    )
    input.dispatchEvent(
      new ClipboardEvent('paste', {
        clipboardData: data,
        bubbles: true,
        cancelable: true,
      }),
    )
  })
}

test('a sent message shows its images and recordings as thumbnails that open', async ({
  page,
}) => {
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto('/')
  await page.getByRole('button', { name: /^OAuth login,/ }).click()
  const composer = page.locator('#composer-input')
  await composer.click()

  await pasteScreenshotAndRecording(page)
  await expect(page.locator('[data-od-id="composer-attachment"]')).toHaveCount(
    2,
  )
  await composer.fill('The header wraps on narrow windows')
  await composer.press('Enter')

  const tiles = page.locator('[data-od-id="message-media"] button')
  await expect(tiles).toHaveCount(2)
  await expect(tiles.nth(0)).toHaveAttribute('title', 'layout.png')
  await expect(tiles.nth(0).locator('img')).toBeVisible()
  await expect(tiles.nth(1)).toHaveAttribute('title', 'flow.mp4')
  // Every tile is its final size before anything loads, so the thread never moves.
  for (const tile of await tiles.all()) {
    const box = (await tile.boundingBox())!
    expect([box.width, box.height]).toEqual([80, 80])
  }
  // The thumbnails stand for the attached line; the bubble keeps only the text.
  await expect(
    page.getByText('The header wraps on narrow windows', { exact: true }),
  ).toBeVisible()
  await expect(page.getByText(/Attached: /)).toHaveCount(0)

  mkdirSync('e2e/output', { recursive: true })
  await tiles.nth(0).scrollIntoViewIfNeeded()
  await page.screenshot({ path: 'e2e/output/message-attachments.png' })

  await tiles.nth(0).click()
  const lightbox = page.getByRole('dialog', { name: 'layout.png' })
  await expect(lightbox.locator('img')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(lightbox).toHaveCount(0)

  await tiles.nth(1).click()
  const player = page.getByRole('dialog', { name: 'flow.mp4' })
  await expect(player.locator('video')).toHaveCount(1)
  await expect(player.getByRole('button', { name: 'Zoom in' })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(player).toHaveCount(0)

  expect(errors).toEqual([])
})
