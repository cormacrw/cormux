import { expect, test, type Page } from '@playwright/test'

async function openAppearance(page: Page) {
  await page.getByRole('button', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Appearance', exact: true }).click()
  return page.locator('[data-od-id="settings-appearance-group"]')
}

test('Mode setting overrides the system theme and persists', async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: 'dark' })
  await page.goto('/')
  const html = page.locator('html')
  await expect(html).toHaveClass(/\bdark\b/)

  const theme = (await openAppearance(page)).getByRole('group', {
    name: 'Mode',
  })
  await expect(theme.getByRole('radio', { name: 'System' })).toBeChecked()
  await theme.getByRole('radio', { name: 'Light' }).click()
  await expect(html).not.toHaveClass(/\bdark\b/)

  // index.html applies the saved choice before first paint.
  await page.reload()
  await expect(html).not.toHaveClass(/\bdark\b/)

  await (
    await openAppearance(page)
  )
    .getByRole('group', { name: 'Mode' })
    .getByRole('radio', { name: 'System' })
    .click()
  await expect(html).toHaveClass(/\bdark\b/)
})

function cssVar(page: Page, name: string) {
  // Resolved through a probe, so var() chains come back as the colour they end at.
  return page.evaluate((name) => {
    const probe = document.createElement('div')
    probe.style.color = `var(${name})`
    document.body.append(probe)
    const value = getComputedStyle(probe).color
    probe.remove()
    return value
  }, name)
}

function primary(page: Page) {
  return cssVar(page, '--primary')
}

test('accent and font sizes apply and persist', async ({ page }) => {
  await page.goto('/')
  const html = page.locator('html')
  const mono = page.locator('.font-mono').first()
  await expect(mono).toHaveCSS('font-family', /JetBrains Mono Variable/)
  await expect
    .poll(() =>
      page.evaluate(() =>
        document.fonts.check("16px 'JetBrains Mono Variable'"),
      ),
    )
    .toBe(true)
  // Blue is the default accent.
  const blue = await primary(page)
  const ring = await cssVar(page, '--ring')
  const glass = await cssVar(page, '--background')

  const panel = await openAppearance(page)
  const accents = panel.getByRole('radiogroup', { name: 'Accent' })
  await expect(accents.getByRole('radio', { name: 'Blue' })).toBeChecked()
  await accents.getByRole('radio', { name: 'Violet' }).click()
  await expect.poll(() => primary(page)).not.toBe(blue)
  const violet = await primary(page)
  // The accent is the buttons and the aurora only: focus rings and the glass stay put.
  expect(await cssVar(page, '--ring')).toBe(ring)
  expect(await cssVar(page, '--background')).toBe(glass)

  await accents.getByRole('radio', { name: 'Orange' }).click()
  await expect.poll(() => primary(page)).not.toBe(violet)
  await accents.getByRole('radio', { name: 'Violet' }).click()

  await panel.getByLabel('UI font size').click()
  await page.getByRole('option', { name: '18px' }).click()
  await expect(html).toHaveCSS('font-size', '18px')

  await panel.getByLabel('Code font size').click()
  await page.getByRole('option', { name: '14px' }).click()

  await panel.getByLabel('Code font', { exact: true }).click()
  const geist = page.getByRole('option', { name: 'Geist Mono' })
  await expect(geist).toBeVisible()
  await page.screenshot({ path: 'e2e/output/appearance-code-font.png' })
  await geist.click()
  await expect(mono).toHaveCSS('font-family', /Geist Mono Variable/)

  await page.reload()
  await expect.poll(() => primary(page)).toBe(violet)
  await expect(html).toHaveCSS('font-size', '18px')
  expect(
    await html.evaluate((el) =>
      getComputedStyle(el).getPropertyValue('--code-font-size').trim(),
    ),
  ).toBe('14px')
  await expect(page.locator('.font-mono').first()).toHaveCSS(
    'font-family',
    /Geist Mono Variable/,
  )
})

test('the aurora sits behind the glass and out of the way', async ({
  page,
}) => {
  await page.goto('/')
  await expect(page.locator('[data-od-id="aurora"]')).toBeAttached()
  await expect(page.locator('[data-od-id="backdrop"]')).toHaveCSS(
    'pointer-events',
    'none',
  )
  // The watermark it replaced is gone, and so is its switch.
  await expect(page.locator('[data-od-id="wordmark"]')).toHaveCount(0)
  const panel = await openAppearance(page)
  await expect(
    panel.getByRole('switch', { name: 'Show wordmark' }),
  ).toHaveCount(0)
})

test('a colour theme saved before accents carries over to its accent', async ({
  page,
}) => {
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('seeded')) {
      sessionStorage.setItem('seeded', '1')
      localStorage.setItem('cormux-theme', 'teal')
    }
  })
  await page.goto('/')
  const accents = (await openAppearance(page)).getByRole('radiogroup', {
    name: 'Accent',
  })
  await expect(accents.getByRole('radio', { name: 'Teal' })).toBeChecked()
})
