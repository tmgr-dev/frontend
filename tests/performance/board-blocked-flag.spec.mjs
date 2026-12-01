import { expect, test } from '@playwright/test';
import { mockApp } from './mockApp.mjs';

// TM-1142: a blocked card shows a red "Blocked" badge with the date and reason, and the "Only blocked tasks" filter
// asks the server for blocked=1 and keeps only blocked cards.
const tasks = [1, 2, 3].map((id) => ({
  id,
  title: id === 2 ? 'Waiting on vendor' : `Fixture task ${id}`,
  description: null,
  status_id: 1,
  workspace_id: 1,
  user_id: 1,
  priority: 'medium',
  order: id,
  common_time: 0,
  start_time: null,
  assignees: [],
  persona_assignees: [],
  blocked: id === 2,
  blocked_at: id === 2 ? '2026-11-28T10:00:00Z' : null,
  blocked_reason: id === 2 ? 'Waiting for API keys' : null,
  blocked_by: id === 2 ? 1 : null,
}));

async function setup(page) {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() =>
    sessionStorage.setItem('tmgr:tours:auto', 'true'),
  );
  await mockApp(page, { taskCount: 3 });
  const requests = [];
  await page.route(/\/api\/tasks\/status\/1(\?.*)?$/, (route) => {
    const url = new URL(route.request().url());
    requests.push(url.searchParams.get('blocked'));
    const onlyBlocked = url.searchParams.get('blocked') === '1';
    return route.fulfill({
      json: { data: onlyBlocked ? tasks.filter((t) => t.blocked) : tasks },
    });
  });
  return requests;
}

test('a blocked card shows the badge with the date and the reason', async ({
  page,
}) => {
  await setup(page);
  await page.goto('/demo/board');

  const blocked = page.locator('[data-task-id="2"]');
  await expect(blocked).toBeVisible();
  const badge = blocked.getByTestId('task-blocked-badge');
  await expect(badge).toBeVisible();
  await expect(badge).toHaveAttribute(
    'title',
    /^Blocked since .+: Waiting for API keys$/,
  );
  await expect(
    page.locator('[data-task-id="1"]').getByTestId('task-blocked-badge'),
  ).toHaveCount(0);
});

test('the blocked filter asks for blocked=1 and keeps only blocked cards', async ({
  page,
}) => {
  const requests = await setup(page);
  await page.goto('/demo/board');
  await expect(page.locator('[data-task-id="1"]')).toBeVisible();

  await page.getByRole('button', { name: /Filters/ }).click();
  await page.locator('input[name="only_blocked"]').check();

  await expect(page).toHaveURL(/[?&]blocked=1/);
  await expect(page.locator('[data-task-id="2"]')).toBeVisible();
  await expect(page.locator('[data-task-id="1"]')).toHaveCount(0);
  await expect(page.locator('[data-task-id="3"]')).toHaveCount(0);
  expect(requests).toContain('1');
});

test('the task form sends the flag only after the person changes it', async ({
  page,
}) => {
  await page.addInitScript(() => {
    sessionStorage.setItem('tmgr:tours:auto', 'true');
    localStorage.setItem('preferred_editor', 'markdown');
  });
  await mockApp(page);
  let task = {
    ...tasks[1],
    id: 1,
    title: 'Original task',
    checkpoints: null,
    created_at: '2026-11-20T10:00:00Z',
    updated_at: '2026-11-28T10:00:00Z',
  };
  const puts = [];
  await page.route('**/api/tasks/1', (route) => {
    if (route.request().method() === 'PUT') {
      const body = route.request().postDataJSON();
      puts.push(body);
      task = {
        ...task,
        title: body.title ?? task.title,
        ...(body.blocked === false
          ? {
              blocked: false,
              blocked_at: null,
              blocked_reason: null,
              blocked_by: null,
            }
          : {}),
      };
    }
    return route.fulfill({ json: { data: task } });
  });
  await page.route('**/api/tasks/1/comments**', (route) =>
    route.fulfill({ json: { data: [] } }),
  );
  await page.goto('/demo/tasks/1');
  const form = page.locator('.new-form-container');
  await expect(form.getByLabel('Task name')).toHaveValue('Original task');
  await expect(form.locator('input[name="blocked"]')).toBeChecked();
  await expect(form.locator('input[name="blocked_reason"]')).toHaveValue(
    'Waiting for API keys',
  );

  await form.getByLabel('Task name').fill('Renamed task');
  await expect.poll(() => puts.length, { timeout: 10_000 }).toBe(1);
  expect(
    Object.keys(puts[0]).filter((key) => key.startsWith('blocked')),
  ).toEqual([]);

  const beforeUncheck = puts.length;
  expect(
    puts.flatMap((body) =>
      Object.keys(body).filter((key) => key.startsWith('blocked')),
    ),
  ).toEqual([]);
  await form.locator('input[name="blocked"]').uncheck();
  await expect(form.locator('input[name="blocked_reason"]')).toHaveCount(0);
  await expect
    .poll(() => JSON.stringify(puts.slice(beforeUncheck)), { timeout: 10_000 })
    .toContain('"blocked":false');
  const unblock = puts
    .slice(beforeUncheck)
    .find((body) => body.blocked === false);
  expect('blocked_reason' in unblock).toBe(false);
});
