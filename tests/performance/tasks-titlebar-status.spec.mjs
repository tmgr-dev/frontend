import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { desktopPage } from './desktopShell.mjs';

const shotsDir = process.env.TM1242_SHOTS;
if (shotsDir) mkdirSync(shotsDir, { recursive: true });

const headerOverflow = (page) =>
  page.evaluate(() => {
    const header = document.querySelector('header');
    return {
      scroll: header.scrollWidth,
      client: header.clientWidth,
      right: document
        .querySelector('[data-testid="titlebar-status-dot"]')
        .getBoundingClientRect().right,
      viewport: window.innerWidth,
    };
  });

for (const width of [1400, 900]) {
  test(`titlebar status cluster at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await desktopPage(page, {}, { appVersion: '0.9.8' });
    await page.goto('/demo/board');
    await expect(page.getByText('Backlog').first()).toBeVisible();

    const fixedFooters = await page
      .locator('footer')
      .evaluateAll(
        (nodes) =>
          nodes.filter((node) => getComputedStyle(node).position === 'fixed')
            .length,
      );
    expect(fixedFooters).toBe(0);

    const dot = page.getByTestId('titlebar-status-dot');
    await expect(dot).toBeVisible();
    await expect(
      page.locator('header').getByTestId('titlebar-status-dot'),
    ).toHaveCount(1);

    const overflow = await headerOverflow(page);
    console.log(`width=${width}`, JSON.stringify(overflow));
    expect(overflow.scroll).toBeLessThanOrEqual(overflow.client);
    expect(overflow.right).toBeLessThanOrEqual(overflow.viewport);

    const canvas = await page.locator('main.app-canvas').boundingBox();
    const bottom = canvas.y + canvas.height;
    console.log(`canvas bottom=${bottom} gap=${800 - bottom}`);
    expect(800 - bottom).toBeLessThanOrEqual(8.5);

    await dot.click();
    await expect(page.getByRole('menuitem', { name: 'v0.9.8' })).toBeVisible();
    await expect(
      page.getByRole('menuitem', { name: 'Check for updates' }),
    ).toBeVisible();

    if (shotsDir) {
      for (const scheme of ['light', 'dark']) {
        await page.emulateMedia({ colorScheme: scheme });
        await page.evaluate(
          (dark) => document.documentElement.classList.toggle('dark', dark),
          scheme === 'dark',
        );
        await page.screenshot({
          path: join(shotsDir, `titlebar-${width}-${scheme}.png`),
        });
      }
    }
  });
}
