import { expect, test } from '@playwright/test';
import { desktopPage } from './desktopShell.mjs';

test.use({ viewport: { width: 1400, height: 850 } });

const openDesktop = async (page, path) => {
  await desktopPage(page, { taskCount: 12 }, {});
  await page.addInitScript(() => {
    window.__suspend = [];
    const inner = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (command, args, options) => {
      if (command === 'screens_suspend') window.__suspend.push(args.suspend);
      return inner(command, args, options);
    };
  });
  await page.goto(path);
  await expect(page.getByTestId('desktop-screen-sidebar')).toBeVisible();
};

const sidebar = (page) => page.getByTestId('desktop-screen-sidebar');
const suspendCalls = (page) => page.evaluate(() => window.__suspend);

test('Tasks screen sidebar lists Main and Categories without Pages', async ({
  page,
}) => {
  await openDesktop(page, '/demo/board');
  await expect(sidebar(page).getByText('Main', { exact: true })).toBeVisible();
  await expect(
    sidebar(page).getByText('Categories', { exact: true }),
  ).toBeVisible();
  await expect(sidebar(page).locator('[data-tour="nav.archive"]')).toHaveCount(
    1,
  );
  await expect(sidebar(page).locator('[data-tour="pages.tree"]')).toHaveCount(
    0,
  );
  await expect(sidebar(page).getByText('Tools', { exact: true })).toHaveCount(
    0,
  );
});

test('Pages screen shows the pages tree', async ({ page }) => {
  await openDesktop(page, '/demo/pages');
  await expect(sidebar(page).locator('[data-tour="pages.tree"]')).toBeVisible();
  await expect(sidebar(page).getByText('Main', { exact: true })).toHaveCount(0);
});

test('More screen has no list', async ({ page }) => {
  await openDesktop(page, '/stats');
  await expect(sidebar(page).getByRole('link')).toHaveCount(0);
  await expect(sidebar(page).locator('[data-tour="pages.tree"]')).toHaveCount(
    0,
  );
});

test('titlebar workspace switcher opens its menu and suspends docked screens', async ({
  page,
}) => {
  await openDesktop(page, '/demo/board');
  await page.getByTestId('titlebar-workspace-switcher').click();
  await expect(page.getByRole('menu')).toBeVisible();
  await expect(page.getByText('Add workspace')).toBeVisible();
  await expect.poll(() => suspendCalls(page)).toEqual([true]);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect.poll(() => suspendCalls(page)).toEqual([true, false]);
});

test('rail avatar opens the user menu', async ({ page }) => {
  await openDesktop(page, '/demo/board');
  await page.getByTestId('rail-user-menu').click();
  await expect(page.getByRole('menu')).toBeVisible();
  await expect(page.getByRole('menu').getByText('Test User')).toBeVisible();
  await expect.poll(() => suspendCalls(page)).toEqual([true]);
  await page.keyboard.press('Escape');
  await expect.poll(() => suspendCalls(page)).toEqual([true, false]);
});

test('More button opens a popover with the tools', async ({ page }) => {
  await openDesktop(page, '/demo/board');
  const more = page.getByTestId('desktop-rail-more');
  await more.click();
  await expect(more).toHaveAttribute('data-state', 'open');
  await expect(
    page.getByRole('dialog').getByRole('link').first(),
  ).toBeVisible();
  await expect.poll(() => suspendCalls(page)).toEqual([true]);
  await page.getByRole('dialog').getByRole('link').first().focus();
  await page.keyboard.press('Escape');
  await expect(more).toHaveAttribute('data-state', 'closed');
  await expect.poll(() => suspendCalls(page)).toEqual([true, false]);
});

test('Cmd+\\ collapses the rail and the choice survives a reload', async ({
  page,
}) => {
  await openDesktop(page, '/demo/board');
  const rail = () =>
    page.evaluate(() =>
      getComputedStyle(document.documentElement)
        .getPropertyValue('--rail-w')
        .trim(),
    );
  await expect.poll(rail).toBe('72px');
  await page.keyboard.press('ControlOrMeta+Backslash');
  await expect.poll(rail).toBe('52px');
  expect(
    await page.evaluate(() => localStorage.getItem('tmgr.rail.collapsed')),
  ).toBe('1');
  await page.reload();
  await expect(sidebar(page)).toBeVisible();
  await expect.poll(rail).toBe('52px');
});

test('local workspace anchors resolve exactly once', async ({ page }) => {
  await desktopPage(page, { account: false }, {});
  await page.goto('/');
  await page.getByTestId('start-local').click();
  await page.getByLabel('Your name').fill('Ada');
  await page.getByRole('button', { name: 'Continue' }).click();
  await expect(page).toHaveURL(/\/local-my-workspace\//);
  for (const anchor of [
    'nav.sidebar',
    'nav.workspace-switcher',
    'nav.user-menu',
    'nav.menu-button',
    'nav.create-account',
    'local.badge',
  ]) {
    const matches = page.locator(`[data-tour="${anchor}"]`);
    await expect(matches, anchor).toHaveCount(1);
    await expect(matches, anchor).toBeVisible();
  }
});
