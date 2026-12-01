import { expect, test } from '@playwright/test';
import { mockApp } from './mockApp.mjs';

// TM-1133: the Telegram groups page creates a one-time link code, lists linked groups with their topics, and unlinks.
async function setup(page, { canManage = true } = {}) {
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
  await page.route('**/api/workspaces/1/telegram/chats**', (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    calls.push(`${request.method()} ${path}`);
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
  return calls;
}

test('an admin creates a link code and unlinks a group', async ({ page }) => {
  const calls = await setup(page);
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
  const calls = await setup(page, { canManage: false });
  await page.goto('/settings/integrations/telegram');

  await expect(
    page.getByText('Only a workspace owner or admin can link Telegram groups.'),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Create a link code' }),
  ).toHaveCount(0);
  expect(calls).toEqual([]);
});
