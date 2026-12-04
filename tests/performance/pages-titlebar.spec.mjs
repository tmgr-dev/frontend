import { expect, test } from '@playwright/test';

import { desktopPage } from './desktopShell.mjs';

const SHOTS = process.env.TM1242_SHOTS;

const titlebar = (page) => page.locator('header:has(#page-header-actions)');
const actions = (page) => page.locator('#page-header-actions');

const openPages = async (page, width) => {
  await page.setViewportSize({ width, height: 850 });
  await desktopPage(page, { taskCount: 12 }, {});
  await page.goto('/demo/pages');
  await expect(page.getByTestId('pages-import')).toBeVisible();
};

for (const width of [1400, 900]) {
  test(`pages actions move to the titlebar at ${width}px`, async ({ page }) => {
    await openPages(page, width);

    await expect(page.getByTestId('pages-index').locator('h1')).toHaveCount(0);
    await expect(
      page.getByTestId('pages-index').getByTestId('pages-import'),
    ).toHaveCount(0);

    for (const name of ['Archive', 'Import', 'Export all', 'Create page']) {
      const button = actions(page).getByRole(
        name === 'Archive' ? 'link' : 'button',
        { name, exact: true },
      );
      await expect(button).toBeVisible();
      await expect(button).toBeEnabled();
    }
    await expect(
      actions(page).getByRole('button', { name: 'Create page' }),
    ).toHaveAttribute('title', 'Create page');

    const create = actions(page).getByRole('button', { name: 'Create page' });
    await expect(create).toHaveText('');
    await expect(create.locator('svg')).toHaveCount(1);

    const exportLabel = actions(page).locator('span', {
      hasText: 'Export all',
    });
    if (width >= 1100) await expect(exportLabel).toBeVisible();
    else await expect(exportLabel).toBeHidden();

    if (SHOTS) {
      await titlebar(page).screenshot({
        path: `${SHOTS}/titlebar-${width}-light.png`,
      });
      await page.emulateMedia({ colorScheme: 'dark' });
      await page.evaluate(() => document.documentElement.classList.add('dark'));
      await titlebar(page).screenshot({
        path: `${SHOTS}/titlebar-${width}-dark.png`,
      });
      await page.evaluate(() =>
        document.documentElement.classList.remove('dark'),
      );
    }
  });
}
