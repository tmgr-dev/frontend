import { expect, test } from '@playwright/test';

const SHOTS = process.env.TM1239_SHOTS;

const NOW = Date.now();
const DAY = 86400000;

const msg = (seq, author, text, over = {}) => ({
  seq,
  author,
  text,
  created_ms: NOW - (60 - seq) * 60000,
  ...over,
});

const filler = (n) =>
  Array.from({ length: n }, (_, i) =>
    msg(
      i + 1,
      i % 3 === 2 ? 'owner' : 'agent',
      `Message ${i + 1}: ${'lorem ipsum dolor sit amet '.repeat((i % 4) + 1)}`,
      {
        created_ms: i < 4 ? NOW - 3 * DAY + i * 60000 : NOW - (40 - i) * 60000,
      },
    ),
  );

const card = (id, messages) => ({
  id,
  created_ms: 1000,
  updated_ms: 1000,
  state: 'open',
  session_gone: false,
  can_reply: true,
  listening: false,
  messages,
  source: { agent: 'claude-code' },
  kind: 'decision',
  blocking: false,
  title: `Card ${id}`,
  facts: [],
  options: [],
  checks: [],
  diffs: [],
  patches: [],
  links: {},
  reply_via: 'mcp',
});

const open = async (page, cards) => {
  await page.addInitScript((list) => {
    window.__sent = [];
    window.__cbs = [];
    window.__cards = list;
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: 'main' } },
      invoke: (cmd, args) => {
        if (cmd === 'decisions_list') return Promise.resolve(window.__cards);
        if (cmd === 'decisions_get')
          return Promise.resolve(window.__cards.find((c) => c.id === args.id));
        if (cmd === 'decisions_message') {
          window.__sent.push(args.message);
          window.__cards = window.__cards.map((c) =>
            c.id === args.id
              ? {
                  ...c,
                  messages: [
                    ...c.messages,
                    {
                      seq: c.messages.length + 1,
                      author: 'owner',
                      text: args.message.text,
                      reply_to: args.message.reply_to,
                      created_ms: Date.now(),
                    },
                  ],
                }
              : c,
          );
        }
        return Promise.resolve(null);
      },
      transformCallback: (cb) => {
        window.__cbs.push(cb);
        return window.__cbs.length;
      },
    };
  }, cards);
  await page.setViewportSize({ width: 1100, height: 700 });
  await page.goto('/decisions.html');
  await page.locator('.card').first().waitFor();
  await page.keyboard.press('c');
  await page.locator('.chat').waitFor();
};

const shot = async (page, name) => {
  if (!SHOTS) return;
  for (const theme of ['light', 'dark']) {
    await page.evaluate(
      (t) => document.documentElement.classList.toggle('dark', t === 'dark'),
      theme,
    );
    await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` });
  }
  await page.evaluate(() => document.documentElement.classList.remove('dark'));
};

const gap = (page) =>
  page.evaluate(() => {
    const el = document.querySelector('.chat');
    return el.scrollHeight - el.scrollTop - el.clientHeight;
  });

const scrollUp = (page) =>
  page.evaluate(() => {
    const el = document.querySelector('.chat');
    el.scrollTop = 0;
    el.dispatchEvent(new Event('scroll'));
  });

const push = (page, extra) =>
  page.evaluate((extra) => {
    window.__cards = window.__cards.map((c, i) =>
      i === 0 ? { ...c, messages: [...c.messages, ...extra] } : c,
    );
    window.__cbs.forEach((cb) =>
      cb({ event: 'decisions://changed', id: 0, payload: null }),
    );
  }, extra);

test('opens at the bottom, shows timestamps', async ({ page }) => {
  await open(page, [card('c_1', filler(30))]);
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator('.msg .when').first()).toHaveAttribute(
    'title',
    /\d{4}/,
  );
  await shot(page, 'at-bottom');
});

test('scrolled up with the jump button and unread count', async ({ page }) => {
  await open(page, [card('c_1', filler(30))]);
  await scrollUp(page);
  await expect(page.locator('.jump')).toBeVisible();
  await expect(page.locator('.jump-n')).toHaveCount(0);
  const before = await page.evaluate(
    () => document.querySelector('.chat').scrollTop,
  );
  await push(page, [
    { seq: 31, author: 'agent', text: 'new one', created_ms: Date.now() },
    { seq: 32, author: 'agent', text: 'new two', created_ms: Date.now() },
  ]);
  await expect(page.locator('.jump-n')).toHaveText('2 new');
  expect(
    await page.evaluate(() => document.querySelector('.chat').scrollTop),
  ).toBe(before);
  await shot(page, 'scrolled-up-jump');
});

test('reply chip, send with reply_to and quote bubble', async ({ page }) => {
  await open(page, [card('c_1', filler(12))]);
  const first = page.locator('.msg[data-seq="1"]');
  await first.hover();
  await first.locator('[data-act="reply"]').click();
  await expect(page.locator('[data-chip="reply"]')).toBeVisible();
  await shot(page, 'reply-chip');
  await page.locator('[data-chip="reply"] .reply-cancel').focus();
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-chip="reply"]')).toHaveCount(0);

  await page.locator('.msg[data-seq="4"]').hover();
  await page.locator('.msg[data-seq="4"] [data-act="reply"]').click();
  await page.locator('[data-input="chat"]').fill('my answer');
  await page.keyboard.press('Enter');
  await expect(page.locator('.quote').first()).toBeVisible();
  const sent = await page.evaluate(() => window.__sent);
  expect(sent[0]).toMatchObject({ text: 'my answer', reply_to: 4 });
  await expect(page.locator('[data-chip="reply"]')).toHaveCount(0);
  await shot(page, 'quote-bubble');
});

test('new messages keep the view at the bottom when it was there', async ({
  page,
}) => {
  await open(page, [card('c_1', filler(30))]);
  await push(page, [
    { seq: 31, author: 'agent', text: 'tail', created_ms: Date.now() },
  ]);
  await expect(page.locator('.msg[data-seq="31"]')).toBeVisible();
  await expect.poll(() => gap(page)).toBeLessThan(2);
  await expect(page.locator('.jump')).toHaveCount(0);
});

test('scroll position survives a card switch', async ({ page }) => {
  await open(page, [card('c_1', filler(30)), card('c_2', filler(5))]);
  await page.evaluate(() => {
    const el = document.querySelector('.chat');
    el.scrollTop = 200;
    el.dispatchEvent(new Event('scroll'));
  });
  const anchor = await page.evaluate(() => {
    const top = document.querySelector('.chat').getBoundingClientRect().top;
    return [...document.querySelectorAll('.msg[data-seq]')].find(
      (el) => el.getBoundingClientRect().bottom > top,
    ).dataset.seq;
  });
  await page.keyboard.press('j');
  await page.waitForTimeout(150);
  await page.keyboard.press('k');
  await page.waitForTimeout(150);
  const again = await page.evaluate(() => {
    const top = document.querySelector('.chat').getBoundingClientRect().top;
    return [...document.querySelectorAll('.msg[data-seq]')].find(
      (el) => el.getBoundingClientRect().bottom > top,
    ).dataset.seq;
  });
  expect(again).toBe(anchor);
});
