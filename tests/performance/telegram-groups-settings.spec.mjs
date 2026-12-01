import { expect, test } from '@playwright/test';
import { mockApp } from './mockApp.mjs';

// TM-1133: the Telegram groups page creates a one-time link code, lists linked groups with their topics, unlinks,
// and manages each group's task feed (consent, language, rules).
async function setup(page, { canManage = true, moduleOff = false } = {}) {
  await page.addInitScript(() =>
    sessionStorage.setItem('tmgr:tours:auto', 'true'),
  );
  await mockApp(page);
  await page.route('**/api/workspaces/1/modules', (route) =>
    route.fulfill({
      json: { data: { configured: true, can_manage: canManage, modules: [] } },
    }),
  );
  let chats = [
    {
      id: 5,
      chat_id: -1001234567890,
      title: 'Team room',
      type: 'supergroup',
      is_forum: true,
      language: 'en',
      active: true,
      linked_at: '2026-12-01T10:00:00Z',
      linked_by_user_id: 1,
      feed_enabled: false,
      feed_enabled_at: null,
      topics: [{ id: 9, message_thread_id: 42, name: 'Releases' }],
    },
  ];
  const calls = [];
  const bodies = [];
  let subscriptions = [];
  await page.route('**/api/workspaces/1/telegram/chats**', (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    calls.push(`${request.method()} ${path}`);
    const body = request.postData() ? request.postDataJSON() : null;
    if (body) bodies.push({ method: request.method(), path, body });
    const sub = path.match(/\/chats\/5\/subscriptions(?:\/(\d+))?$/);
    if (sub) {
      if (request.method() === 'POST') {
        const created = { id: 21, ...body };
        subscriptions = [...subscriptions, created];
        return route.fulfill({ status: 201, json: { data: created } });
      }
      if (request.method() === 'DELETE') {
        subscriptions = subscriptions.filter((s) => s.id !== Number(sub[1]));
        return route.fulfill({ status: 204, body: '' });
      }
      return route.fulfill({ json: { data: subscriptions } });
    }
    if (request.method() === 'PATCH') {
      if (moduleOff && body.feed_enabled === true) {
        return route.fulfill({
          status: 422,
          json: { message: 'telegram_module_off' },
        });
      }
      chats = chats.map((chat) =>
        path.endsWith(`/${chat.id}`) ? { ...chat, ...body } : chat,
      );
      return route.fulfill({ json: { data: chats[0] } });
    }
    if (request.method() === 'POST' && path.endsWith('/link-code')) {
      return route.fulfill({
        status: 201,
        json: {
          data: {
            code: 'abcDEF123456abcDEF123456',
            link: 'https://t.me/tmgr_bot?startgroup=abcDEF123456abcDEF123456',
            command: '/link@tmgr_bot abcDEF123456abcDEF123456',
            expires_at: '2026-12-01T10:30:00Z',
          },
        },
      });
    }
    if (request.method() === 'DELETE') {
      chats = chats.filter((chat) => !path.endsWith(`/${chat.id}`));
      return route.fulfill({ status: 204, body: '' });
    }
    return route.fulfill({ json: { data: chats } });
  });
  return { calls, bodies };
}

test('an admin creates a link code and unlinks a group', async ({ page }) => {
  const { calls } = await setup(page);
  await page.goto('/settings/integrations/telegram');

  const group = page.getByTestId('telegram-linked-group');
  await expect(group).toContainText('Team room');
  await expect(group).toContainText('Linked');
  await expect(group).toContainText('Releases');

  await page.getByRole('button', { name: 'Create a link code' }).click();
  await expect(page.getByTestId('telegram-startgroup-link')).toHaveAttribute(
    'href',
    'https://t.me/tmgr_bot?startgroup=abcDEF123456abcDEF123456',
  );
  await expect(page.getByTestId('telegram-link-command')).toHaveText(
    '/link@tmgr_bot abcDEF123456abcDEF123456',
  );

  await group.getByRole('button', { name: 'Unlink' }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Unlink' })
    .click();
  await expect(page.getByTestId('telegram-linked-group')).toHaveCount(0);
  expect(calls).toContain('DELETE /api/workspaces/1/telegram/chats/5');
});

test('a member who cannot manage the workspace is asked to find an admin', async ({
  page,
}) => {
  const { calls } = await setup(page, { canManage: false });
  await page.goto('/settings/integrations/telegram');

  await expect(
    page.getByText('Only a workspace owner or admin can link Telegram groups.'),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Create a link code' }),
  ).toHaveCount(0);
  expect(calls).toEqual([]);
});

test('an admin turns the feed on with consent, picks its language and adds a rule', async ({
  page,
}) => {
  const { bodies } = await setup(page);
  await page.goto('/settings/integrations/telegram');

  const group = page.getByTestId('telegram-linked-group');
  await group.getByRole('button', { name: 'Feed' }).click();
  const panel = page.getByTestId('telegram-feed-panel');
  await expect(panel.getByTestId('telegram-feed-state')).toHaveText(
    'The feed is off. Nothing is posted into this group.',
  );
  await expect(panel).toContainText('No rules yet');

  await panel.getByRole('button', { name: 'Turn on the feed' }).click();
  const consent = page.getByRole('alertdialog');
  await expect(consent).toContainText(
    'whether they are workspace members or not',
  );
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await expect(panel.getByTestId('telegram-feed-state')).toHaveText(
    'The feed is on: subscribed tasks are posted into this group.',
  );
  await expect(group).toContainText('Task feed');

  await panel.getByTestId('telegram-feed-language').selectOption('ru');
  await expect(panel.getByTestId('telegram-feed-language')).toHaveValue('ru');

  await panel.getByTestId('telegram-feed-topic').selectOption('42');
  await panel.getByLabel('Status changed').check();
  await panel.getByLabel('Backlog').check();
  await panel.getByRole('button', { name: 'Add rule' }).click();
  const rule = panel.getByTestId('telegram-feed-rule');
  await expect(rule).toContainText('Topic: Releases');
  await expect(rule).toContainText('Status changed');
  await expect(rule).toContainText('only into Backlog');

  expect(bodies.map((b) => b.body)).toEqual([
    { feed_enabled: true },
    { language: 'ru' },
    {
      message_thread_id: 42,
      project_category_id: null,
      events: ['task_status_changed'],
      min_priority: null,
      status_ids: [1],
    },
  ]);

  await rule.getByRole('button', { name: 'Remove' }).click();
  await expect(panel.getByTestId('telegram-feed-rule')).toHaveCount(0);
});

test('turning the feed on with the module off explains what to do', async ({
  page,
}) => {
  await setup(page, { moduleOff: true });
  await page.goto('/settings/integrations/telegram');

  await page
    .getByTestId('telegram-linked-group')
    .getByRole('button', { name: 'Feed' })
    .click();
  const panel = page.getByTestId('telegram-feed-panel');
  await panel.getByRole('button', { name: 'Turn on the feed' }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Turn on' })
    .click();
  await expect(panel.getByTestId('telegram-feed-error')).toHaveText(
    'Turn on the Telegram bot in Settings → Modules first.',
  );
  await expect(panel.getByTestId('telegram-feed-state')).toContainText(
    'The feed is off',
  );
});
