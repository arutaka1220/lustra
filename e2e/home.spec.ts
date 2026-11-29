import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const appUrl =
    process.env.LUSTRA_E2E_FILE_MODE === '1' ? pathToFileURL(resolve('dist/index.html')).href : '/'

test('home screen loads and offers photo import', async ({ page }) => {
    await page.goto(appUrl)
    await expect(page.getByRole('heading').first()).toBeVisible()
    await expect(page.getByRole('button', { name: /import photos/i })).toBeVisible()
})

test('Home import creates a fresh photo import session', async ({ page }) => {
    await page.goto(appUrl)
    await page.getByRole('button', { name: /import photos/i }).click()
    await page
        .locator('input[type=file]')
        .first()
        .setInputFiles([
            resolve('src-tauri/tests/fixtures/test_exif_01.jpg'),
            resolve('src-tauri/tests/fixtures/test_exif_02.png'),
        ])
    await page.getByRole('button', { name: /got it/i }).click()
    await expect(page.getByRole('heading', { name: /choose your photos/i })).toBeVisible()
    await expect(page.getByText('test_exif_01.jpg')).toBeVisible()
    await expect(page.getByText('test_exif_02.png')).toBeVisible()
    await page.getByRole('button', { name: /import 2 photos/i }).click()
    await expect(page.getByRole('region', { name: /photos/i })).toBeVisible({ timeout: 10_000 })
    await expect(page.getByRole('button', { name: /all photos/i })).toBeVisible()
    await expect(page.getByRole('img', { name: 'test_exif_01.jpg' })).toBeVisible()
    const padding = page.getByRole('button', { name: 'Padding', exact: true })
    if ((await padding.getAttribute('aria-expanded')) !== 'true') await padding.click()
    await expect(page.getByRole('button', { name: 'Save as Global Defaults' })).toHaveCount(0)
    await page.getByRole('button', { name: 'Custom frame color' }).click()
    await page.getByRole('button', { name: /custom frame color/i }).click()
    const picker = page.getByRole('dialog', { name: 'Frame Color' })
    await picker.getByRole('textbox', { name: 'HEX' }).fill('#123ABC')
    await expect(
        page.getByRole('button', { name: /custom frame color/i }).locator('.style-preview'),
    ).toHaveCSS('background-color', 'rgb(18, 58, 188)')
    await page.getByRole('button', { name: /save current color/i }).click()
    await expect(page.getByRole('region', { name: 'My Palette 1 / 16' })).toBeVisible()
    await page.locator('.custom-color__popover button[aria-label="Close color picker"]').click()
    await page.getByRole('button', { name: /link left & right/i }).click()
    await expect(page.getByRole('button', { name: /link left & right/i })).toHaveAttribute(
        'aria-pressed',
        'false',
    )
    await page.getByRole('button', { name: /hide filmstrip/i }).click()
    await expect(page.getByRole('button', { name: /show filmstrip/i })).toBeVisible()
    await page.getByRole('button', { name: /show filmstrip/i }).click()
    const filmstrip = page.getByRole('region', { name: /photos/i })
    const resizeHandle = filmstrip.getByRole('separator', { name: /resize filmstrip/i })
    await resizeHandle.dblclick()
    await expect(resizeHandle).toHaveAttribute('aria-valuenow', '140')
    const beforeResize = await filmstrip.boundingBox()
    const previewBeforeResize = await page.locator('.preview-stage-wrap').boundingBox()
    if (!beforeResize || !previewBeforeResize) throw new Error('Could not measure editor layout')
    await page.mouse.move(beforeResize.x + beforeResize.width / 2, beforeResize.y + 2)
    await page.mouse.down()
    await page.mouse.move(beforeResize.x + beforeResize.width / 2, beforeResize.y - 90, {
        steps: 8,
    })
    await page.mouse.up()
    await expect
        .poll(async () => Number(await resizeHandle.getAttribute('aria-valuenow')))
        .toBeGreaterThan(220)
    const resizedHeight = await resizeHandle.getAttribute('aria-valuenow')
    const previewAfterResize = await page.locator('.preview-stage-wrap').boundingBox()
    expect(previewAfterResize?.height).toBeLessThan(previewBeforeResize.height)
    await page.getByRole('button', { name: /hide filmstrip/i }).click()
    await page.getByRole('button', { name: /show filmstrip/i }).click()
    await expect(resizeHandle).toHaveAttribute('aria-valuenow', resizedHeight ?? '')
    await resizeHandle.dblclick()
    await expect(resizeHandle).toHaveAttribute('aria-valuenow', '140')
    await resizeHandle.focus()
    await page.keyboard.press('ArrowUp')
    await expect(resizeHandle).toHaveAttribute('aria-valuenow', '148')
    await expect
        .poll(() =>
            page.evaluate(() => localStorage.getItem('lustra.preferences.editor.filmstrip-height')),
        )
        .toBe('148')
    await page.reload()
    await page.getByRole('button', { name: /import photos/i }).click()
    await page
        .locator('input[type=file]')
        .first()
        .setInputFiles([
            resolve('src-tauri/tests/fixtures/test_exif_01.jpg'),
            resolve('src-tauri/tests/fixtures/test_exif_02.png'),
        ])
    await page.getByRole('button', { name: /import 2 photos/i }).click()
    const restoredHandle = page
        .getByRole('region', { name: /photos/i })
        .getByRole('separator', { name: /resize filmstrip/i })
    await expect(restoredHandle).toHaveAttribute('aria-valuenow', '148')
    const switchStarted = await page.evaluate(() => performance.now())
    await page.getByRole('button', { name: /next photo/i }).click()
    await expect(page.getByRole('img', { name: 'test_exif_02.png' })).toBeVisible()
    const switchElapsed = await page.evaluate(
        (started) => performance.now() - started,
        switchStarted,
    )
    console.info(`[perf] next-photo switch to preloaded fixture: ${switchElapsed.toFixed(1)} ms`)
})
