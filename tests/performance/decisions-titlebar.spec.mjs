import { expect, test } from '@playwright/test';
import { desktopPage } from './desktopShell.mjs';

const SHOTS = process.env.TM1240_SHOTS;

const card = (id) => ({
  id,
  created_ms: 1000,
  updated_ms: 1000,
  state: 'open',
  session_gone: false,
  can_reply: true,
  listening: false,
  messages: [],
  source: { agent: 'claude-code' },
  kind: 'decision',
  blocking: false,
  title: `Card ${id}: pick a path for the release`,
  facts: [],
  options: [{ id: 'a', label: 'Option A' }],
  checks: [{ name: 'lint', status: 'passed' }],
  diffs: [],
  patches: [],
  links: {},
  reply_via: 'mcp',
});

const themes = async (page, name) => {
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

const openChild = async (page, { embedded, width }) => {
  await page.addInitScript(() => {
    window.__calls = [];
    window.__cbs = [];
    window.__listeners = {};
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: 'decisions' } },
      invoke: (cmd, args) => {
        window.__calls.push({ cmd, args });
        if (cmd === 'plugin:event|listen') {
          (window.__listeners[args.event] ??= []).push(args.handler);
          return Promise.resolve(args.handler);
        }
        if (cmd === 'decisions_list')
          return Promise.resolve([
            {
              ...window.__card('c_1'),
            },
            window.__card('c_2'),
          ]);
        if (cmd === 'decisions_get')
          return Promise.resolve(window.__card(args.id));
        return Promise.resolve(null);
      },
      transformCallback: (cb) => {
        window.__cbs.push(cb);
        return window.__cbs.length;
      },
    };
  });
  await page.addInitScript((src) => {
    window.__card = new Function(`return (${src})`)();
  }, card.toString());
  await page.setViewportSize({ width, height: 700 });
  await page.goto(embedded ? '/decisions.html?embedded=1' : '/decisions.html');
  await page.locator('.card').first().waitFor();
};

for (const width of [1400, 900]) {
  test(`popped-out window ${width}px: no brand row, tabs in the titlebar`, async ({
    page,
  }) => {
    await openChild(page, { embedded: false, width });
    await expect(page.locator('.ws')).toHaveCount(0);
    await expect(page.locator('.titlebar .tabs button')).toHaveCount(3);
    await expect(page.locator('.titlebar')).toContainText('pending');
    const top = await page.evaluate(() => ({
      bar: document.querySelector('.titlebar').getBoundingClientRect().bottom,
      queue: document.querySelector('.sect').getBoundingClientRect().top,
    }));
    expect(top.queue - top.bar).toBeLessThan(14);
    const overlap = await page.evaluate(() => {
      const t = document.querySelector('.wtitle').getBoundingClientRect();
      const b = document
        .querySelector('.titlebar .tabs')
        .getBoundingClientRect();
      return t.right > b.left + 1;
    });
    expect(overlap).toBe(false);
    await page.locator('.titlebar .tabs button').nth(1).click();
    await expect(page.locator('.titlebar .tabs button').nth(1)).toHaveClass(
      /on/,
    );
    await themes(page, `popped-${width}`);
  });

  test(`docked child ${width}px: no tabs inside, state published`, async ({
    page,
  }) => {
    await openChild(page, { embedded: true, width });
    await expect(page.locator('.ws')).toHaveCount(0);
    await expect(page.locator('.tabs')).toHaveCount(0);
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.__calls.filter((c) => c.cmd === 'decisions_tabs_state'),
        ),
      )
      .toContainEqual({
        cmd: 'decisions_tabs_state',
        args: { state: { visible: true, tab: 'diff', threads: 0, checks: 1 } },
      });
    const top = await page.evaluate(
      () => document.querySelector('.sect').getBoundingClientRect().top,
    );
    expect(top).toBeLessThan(14);
    await page.evaluate(() =>
      window.__listeners['decisions://tab-select'].forEach((id) =>
        window.__cbs[id - 1]({
          event: 'decisions://tab-select',
          id,
          payload: { action: 'checks' },
        }),
      ),
    );
    await expect(page.locator('.pane, .checks').first()).toBeVisible();
    await themes(page, `docked-child-${width}`);
  });

  test(`docked main bar ${width}px: tabs before Pop out`, async ({ page }) => {
    await desktopPage(page, { taskCount: 3 }, {});
    await page.setViewportSize({ width, height: 700 });
    await page.addInitScript(() => {
      window.__calls = [];
      const inner = window.__TAURI_INTERNALS__.invoke;
      window.__TAURI_INTERNALS__.invoke = (c, a, o) => {
        window.__calls.push({ cmd: c, args: a });
        if (c === 'screens_active') return Promise.resolve('decisions');
        if (c === 'decisions_open_count') return Promise.resolve(5);
        return inner(c, a, o);
      };
    });
    await page.goto('/demo/board');
    await expect(page.getByTestId('desktop-screen-sidebar')).toBeVisible();
    await expect(page.getByTestId('docked-screen-bar')).toBeVisible();
    await page.evaluate(() =>
      window.__emit('screens://decisions-tabs', {
        visible: true,
        tab: 'diff',
        threads: 2,
        checks: 3,
      }),
    );
    const bar = page.getByTestId('docked-screen-bar');
    await expect(bar.getByRole('tab')).toHaveCount(3);
    const geometry = await page.evaluate(() => {
      const bar = document.querySelector('[data-testid="docked-screen-bar"]');
      const title = bar.querySelector('span');
      const tabs = bar.querySelector('[role="tablist"]');
      const pop = bar.querySelector('[data-testid="docked-screen-pop-out"]');
      return {
        title: title.getBoundingClientRect(),
        tabs: tabs.getBoundingClientRect(),
        pop: pop.getBoundingClientRect(),
      };
    });
    expect(geometry.title.right).toBeLessThanOrEqual(geometry.tabs.left + 1);
    expect(geometry.tabs.right).toBeLessThanOrEqual(geometry.pop.left + 1);
    await bar.getByRole('tab').nth(2).click();
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.__calls.filter((c) => c.cmd === 'decisions_tab_select'),
        ),
      )
      .toContainEqual({
        cmd: 'decisions_tab_select',
        args: { action: 'chat' },
      });
    await page.screenshot({
      path: SHOTS ? `${SHOTS}/docked-bar-${width}-light.png` : undefined,
      clip: { x: 0, y: 0, width, height: 120 },
    });
    await page.evaluate(() => document.documentElement.classList.add('dark'));
    await page.screenshot({
      path: SHOTS ? `${SHOTS}/docked-bar-${width}-dark.png` : undefined,
      clip: { x: 0, y: 0, width, height: 120 },
    });
  });
}
