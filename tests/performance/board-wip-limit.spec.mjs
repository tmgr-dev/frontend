import { expect, test } from '@playwright/test';
import { mockApp } from './mockApp.mjs';

// TM-1135: a column with a WIP limit shows `n / limit`; over the limit it uses the warning colour, and with
// filters on the chip shows the unfiltered total from task-counts.
const statuses = [
  {
    id: 1,
    name: 'Backlog',
    type: 'default',
    pivot: {
      order: 1,
      is_active: true,
      wip_limit: 2,
      counts_in_progress: true,
    },
  },
  {
    id: 2,
    name: 'Review',
    type: 'active',
    pivot: {
      order: 2,
      is_active: true,
      wip_limit: 5,
      counts_in_progress: false,
    },
  },
  {
    id: 3,
    name: 'Done',
    type: 'completed',
    pivot: {
      order: 3,
      is_active: true,
      wip_limit: null,
      counts_in_progress: true,
    },
  },
].map((status) => ({ ...status, color: '#888888' }));

async function setup(page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await mockApp(page, { taskCount: 3 });
  await page.route(/\/api\/(workspaces\/)?statuses$/, (route) =>
    route.fulfill({ json: { data: statuses } }),
  );
  await page.route(/\/api\/tasks\/status\/[23](\?.*)?$/, (route) =>
    route.fulfill({ json: { data: [] } }),
  );
  const counts = [];
  await page.route(
    /\/api\/workspaces\/\d+\/statuses\/task-counts$/,
    (route) => {
      counts.push(route.request().url());
      return route.fulfill({
        json: {
          data: [
            { status_id: 1, count: 7 },
            { status_id: 2, count: 1 },
          ],
        },
      });
    },
  );
  return counts;
}

test('a column over its WIP limit shows n / limit in the warning colour', async ({
  page,
}) => {
  await setup(page);
  await page.goto('/demo/board');

  const over = page.getByTestId('wip-badge').filter({ hasText: '3 / 2' });
  await expect(over).toBeVisible();
  await expect(over).toHaveClass(/text-status-fix-fg/);
  await expect(over).toHaveAttribute(
    'title',
    'Tasks in this column: 3. WIP limit: 2.',
  );

  const under = page.getByTestId('wip-badge').filter({ hasText: '0 / 5' });
  await expect(under).toBeVisible();
  await expect(under).not.toHaveClass(/text-status-fix-fg/);
  await expect(page.getByTestId('wip-badge')).toHaveCount(2);
});

test('with filters on, the limit chip shows the unfiltered total from task-counts', async ({
  page,
}) => {
  const counts = await setup(page);
  await page.goto('/demo/board?search=Original');

  const chip = page.getByTestId('wip-badge').filter({ hasText: '7 / 2' });
  await expect(chip).toBeVisible();
  await expect(chip).toHaveClass(/rounded-pill/);
  await expect(chip).toHaveClass(/text-status-fix-fg/);
  await expect(chip).toHaveAttribute(
    'title',
    'Tasks in this column: 7. WIP limit: 2. Filters are not applied to this count.',
  );
  await expect(
    page.getByTestId('wip-badge').filter({ hasText: '1 / 5' }),
  ).not.toHaveClass(/text-status-fix-fg/);
  expect(counts.length).toBeGreaterThan(0);
});

test('changing only the limit sends the board PATCH and no PUT of the shared status', async ({
  page,
}) => {
  await setup(page);
  const writes = [];
  await page.route(/\/api\/statuses\/\d+$/, (route) => {
    writes.push(
      `${route.request().method()} ${new URL(route.request().url()).pathname}`,
    );
    return route.fulfill({ json: { data: statuses[1] } });
  });
  await page.route(/\/api\/workspaces\/\d+\/statuses\/\d+\/board$/, (route) => {
    writes.push(
      `${route.request().method()} ${new URL(route.request().url()).pathname} ${route.request().postData()}`,
    );
    return route.fulfill({
      json: {
        data: {
          status_id: 2,
          is_active: true,
          order: 2,
          wip_limit: 3,
          counts_in_progress: false,
        },
      },
    });
  });
  await page.goto('/demo/board');

  const review = page
    .locator('.board-container__item')
    .filter({ hasText: 'Review' });
  await review.getByRole('button', { name: 'Open options' }).click();
  await page.getByRole('menuitem', { name: 'Edit status' }).click();
  const limit = page.locator('input[name="wip_limit"]');
  await expect(limit).toHaveValue('5');
  await expect(
    page.locator('input[name="counts_in_progress"]'),
  ).not.toBeChecked();
  await limit.fill('3');
  await page.getByRole('button', { name: 'Save', exact: true }).click();

  await expect
    .poll(() => writes)
    .toEqual(['PATCH /api/workspaces/1/statuses/2/board {"wip_limit":3}']);
});
