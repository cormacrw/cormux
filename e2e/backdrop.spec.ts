import { expect, test } from '@playwright/test'

// The aurora drifts only while Cormux is in front: behind another app it would have the
// compositor redraw a full-screen blend every frame for nobody.
test('the aurora holds still while the window is in the background', async ({
  page,
}) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'New thread' })).toBeVisible()
  const states = () =>
    page.evaluate(() =>
      [...document.querySelectorAll('[data-od-id="aurora"] > *')].map(
        (field) => getComputedStyle(field).animationPlayState,
      ),
    )
  await expect.poll(states).toEqual(['running', 'running', 'running'])

  await page.evaluate(() => {
    const focused = { value: false }
    Object.assign(window, { focusedForTest: focused })
    document.hasFocus = () => focused.value
    window.dispatchEvent(new Event('blur'))
  })
  await expect.poll(states).toEqual(['paused', 'paused', 'paused'])

  await page.evaluate(() => {
    ;(
      window as unknown as { focusedForTest: { value: boolean } }
    ).focusedForTest.value = true
    window.dispatchEvent(new Event('focus'))
  })
  await expect.poll(states).toEqual(['running', 'running', 'running'])
})
