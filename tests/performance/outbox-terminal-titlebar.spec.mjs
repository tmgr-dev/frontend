import { expect, test } from '@playwright/test';
import { desktopPage } from './desktopShell.mjs';

const SHOTS = process.env.TM1242_SHOTS;

const item = (id, state) => ({
  id,
  channel: 'telegram',
  who: `Person ${id}`,
  where: 'Chat',
  urgency: 'normal',
  contextMessages: [],
  variants: [],
  activeVariantIndex: 0,
  draftText: `Draft ${id}`,
  state,
  createdAt: 1000,
  updatedAt: 1000,
});

const OUTBOX_ITEMS = [
  item('o1', 'pending'),
  item('o2', 'pending'),
  item('o3', 'done'),
];

const TITLES = [
  'Deploying the staging environment for release',
  'Investigating a very long running build pipeline',
  'Database migration rehearsal on the replica',
  'Interactive rebase of the feature branch',
  'Tailing production logs for the payments service',
  'Scratch shell',
];

const sessionFor = (index) => ({
  id: `s${index + 1}`,
  name: TITLES[index],
  cwd: '/work',
  state: { kind: 'working', sinceMs: 0, detail: null },
  createdMs: 0,
  program: [],
  shell: null,
});

const tabsFixture = () => {
  const tabs = TITLES.map((_, index) => ({
    id: `t${index + 1}`,
    layout: {
      root: { kind: 'leaf', id: 'l1', session: `s${index + 1}` },
      focus: 'l1',
      seq: 1,
    },
  }));
  return { tabs, active: 't1', seq: TITLES.length };
};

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

const barShots = async (page, width, name) => {
  if (!SHOTS) return;
  for (const theme of ['light', 'dark']) {
    await page.evaluate(
      (t) => document.documentElement.classList.toggle('dark', t === 'dark'),
      theme,
    );
    await page.screenshot({
      path: `${SHOTS}/${name}-${theme}.png`,
      clip: { x: 0, y: 0, width, height: 120 },
    });
  }
  await page.evaluate(() => document.documentElement.classList.remove('dark'));
};

const installChild = (init) => {
  window.__calls = [];
  window.__cbs = [];
  window.__listeners = {};
  window.__fire = (event, payload) =>
    (window.__listeners[event] ?? []).forEach((id) =>
      window.__cbs[id - 1]({ event, id, payload }),
    );
  if (init.tabs) localStorage.setItem('terminal.tabs.v1', init.tabs);
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: init.label } },
    transformCallback: (cb) => {
      window.__cbs.push(cb);
      return window.__cbs.length;
    },
    unregisterCallback: () => {},
    invoke: async (cmd, args = {}) => {
      window.__calls.push({ cmd, args });
      switch (cmd) {
        case 'plugin:event|listen':
          (window.__listeners[args.event] ??= []).push(args.handler);
          return args.handler;
        case 'outbox_list':
          return init.outbox;
        case 'outbox_pending_count':
          return init.outbox.filter((i) => i.state === 'pending').length;
        case 'decisions_open_count':
          return 0;
        case 'shell_caps':
          return { shell: true, programStatus: false };
        case 'shell_machines':
          return [
            { id: 'local', name: 'This machine', local: true, enabled: true },
          ];
        case 'shell_list':
          return init.sessions;
        case 'shell_attach':
          return { handle: `h-${args.session}`, session: init.sessions[0] };
        case 'manager_stt_settings_get':
          return { llm: { enabled: false } };
        default:
          return null;
      }
    },
  };
};

const calls = (page, cmd) =>
  page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);

const fire = (page, event, payload) =>
  page.evaluate(([e, p]) => window.__fire(e, p), [event, payload]);

const openOutbox = async (page, { embedded, width }) => {
  await page.addInitScript(installChild, {
    label: 'outbox',
    outbox: OUTBOX_ITEMS,
  });
  await page.setViewportSize({ width, height: 700 });
  await page.goto(embedded ? '/outbox.html?embedded=1' : '/outbox.html');
  await page.locator('.ob-item').first().waitFor();
};

const openTerminal = async (page, { embedded, width }) => {
  await page.addInitScript(installChild, {
    label: 'terminal',
    sessions: TITLES.map((_, i) => sessionFor(i)),
    tabs: JSON.stringify(tabsFixture()),
    outbox: [],
  });
  await page.setViewportSize({ width, height: 700 });
  await page.goto(embedded ? '/terminal.html?embedded=1' : '/terminal.html');
  await page.locator('.ts-body').waitFor();
};

const openMain = async (page, { width, screen }) => {
  await desktopPage(page, { taskCount: 3 }, {});
  await page.setViewportSize({ width, height: 700 });
  await page.addInitScript((active) => {
    window.__calls = [];
    const inner = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (c, a, o) => {
      window.__calls.push({ cmd: c, args: a });
      if (c === 'screens_active') return Promise.resolve(active);
      if (c === 'decisions_open_count') return Promise.resolve(0);
      if (c === 'outbox_pending_count') return Promise.resolve(2);
      return inner(c, a, o);
    };
  }, screen);
  await page.goto('/demo/board');
  await expect(page.getByTestId('desktop-screen-sidebar')).toBeVisible();
  await expect(page.getByTestId('docked-screen-bar')).toBeVisible();
};

const barGeometry = (page, selectors) =>
  page.evaluate((sel) => {
    const bar = document.querySelector('[data-testid="docked-screen-bar"]');
    const out = {};
    for (const [key, query] of Object.entries(sel)) {
      const el = bar.querySelector(query);
      out[key] = el ? el.getBoundingClientRect().toJSON() : null;
    }
    return out;
  }, selectors);

for (const width of [1400, 900]) {
  test(`outbox popped ${width}px: own header row with progress and Focus`, async ({
    page,
  }) => {
    await openOutbox(page, { embedded: false, width });
    const bar = page.locator('.ob-titlebar');
    await expect(bar).toHaveCount(1);
    await expect(bar).toBeVisible();
    await expect(bar.locator('.ob-prog-txt')).toContainText('1 / 3');
    await expect(page.getByTestId('outbox-focus-toggle')).toBeVisible();
    await themes(page, `outbox-popped-${width}`);
  });

  test(`outbox docked child ${width}px: no header row, state published, focus action`, async ({
    page,
  }) => {
    await openOutbox(page, { embedded: true, width });
    await expect(page.locator('.ob-titlebar')).toHaveCount(0);
    await expect
      .poll(() => calls(page, 'outbox_header_state'))
      .toContainEqual({
        cmd: 'outbox_header_state',
        args: {
          state: {
            visible: true,
            done: 1,
            total: 3,
            pending: 2,
            focus: false,
          },
        },
      });
    const top = await page.evaluate(
      () => document.body.firstElementChild.getBoundingClientRect().top,
    );
    expect(top).toBeLessThan(14);
    const firstTop = await page.evaluate(
      () => document.querySelector('.ob-body').getBoundingClientRect().top,
    );
    expect(firstTop).toBeLessThan(14);
    await fire(page, 'outbox://header-action', { action: 'focus' });
    await expect(page.locator('.ob-body')).toHaveClass(/focus/);
    await expect
      .poll(async () =>
        (await calls(page, 'outbox_header_state')).some(
          (c) => c.args.state.focus === true,
        ),
      )
      .toBe(true);
    await fire(page, 'outbox://header-action', { action: 'focus' });
    await expect(page.locator('.ob-body')).not.toHaveClass(/focus/);
    await themes(page, `outbox-docked-child-${width}`);
  });

  test(`outbox docked main bar ${width}px: progress and Focus, no overlap`, async ({
    page,
  }) => {
    await openMain(page, { width, screen: 'outbox' });
    await page.evaluate(() =>
      window.__emit('screens://outbox-header', {
        visible: true,
        done: 1,
        total: 3,
        pending: 2,
        focus: false,
      }),
    );
    const bar = page.getByTestId('docked-screen-bar');
    await expect(bar.getByTestId('outbox-progress-text')).toContainText(
      '1 / 3',
    );
    const focus = bar.getByTestId('outbox-focus-toggle');
    await expect(focus).toBeVisible();
    await expect(focus).toHaveAttribute('aria-pressed', 'false');
    const g = await barGeometry(page, {
      title: 'span',
      header: '[data-testid="docked-outbox-header"]',
      pop: '[data-testid="docked-screen-pop-out"]',
    });
    expect(g.title.right).toBeLessThanOrEqual(g.header.left + 1);
    expect(g.header.right).toBeLessThanOrEqual(g.pop.left + 1);
    await focus.click();
    await expect
      .poll(() => calls(page, 'outbox_header_action'))
      .toContainEqual({
        cmd: 'outbox_header_action',
        args: { action: 'focus' },
      });
    await barShots(page, width, `outbox-docked-bar-${width}`);
  });

  test(`terminal popped ${width}px: own tabs row`, async ({ page }) => {
    await openTerminal(page, { embedded: false, width });
    await expect(page.locator('.ts-tabs')).toHaveCount(1);
    await expect(page.locator('.ts-tabs .ts-tab')).toHaveCount(6);
    await expect(page.getByTestId('autocomplete-toggle')).toBeVisible();
    await themes(page, `terminal-popped-${width}`);
  });

  test(`terminal docked child ${width}px: no tabs row, state published, actions`, async ({
    page,
  }) => {
    await openTerminal(page, { embedded: true, width });
    await expect(page.locator('.ts-tabs')).toHaveCount(0);
    await expect
      .poll(async () => {
        const list = await calls(page, 'terminal_header_state');
        return list.at(-1)?.args.state;
      })
      .toMatchObject({
        visible: true,
        activeId: 't1',
        voice: 'idle',
        autocomplete: expect.any(Boolean),
        polish: expect.any(Boolean),
        llmReady: false,
        tabs: expect.arrayContaining([
          expect.objectContaining({ id: 't1', title: TITLES[0] }),
          expect.objectContaining({ id: 't6', title: TITLES[5] }),
        ]),
      });
    const top = await page.evaluate(
      () => document.querySelector('.ts-body').getBoundingClientRect().top,
    );
    expect(top).toBeLessThan(14);

    const lastState = async () =>
      (await calls(page, 'terminal_header_state')).at(-1).args.state;

    await fire(page, 'terminal://header-action', {
      action: 'select',
      id: 't3',
    });
    await expect.poll(async () => (await lastState()).activeId).toBe('t3');

    const before = (await lastState()).autocomplete;
    await fire(page, 'terminal://header-action', { action: 'autocomplete' });
    await expect
      .poll(async () => (await lastState()).autocomplete)
      .toBe(!before);

    await fire(page, 'terminal://header-action', { action: 'polish' });
    expect((await lastState()).polish).toBe(false);

    await fire(page, 'terminal://header-action', { action: 'new' });
    await expect(
      page.getByRole('dialog', { name: 'New terminal' }),
    ).toBeVisible();
    await page.keyboard.press('Escape');

    await fire(page, 'terminal://header-action', { action: 'close', id: 't3' });
    await expect
      .poll(async () => (await lastState()).tabs.map((t) => t.id))
      .not.toContain('t3');
    await themes(page, `terminal-docked-child-${width}`);
  });

  test(`terminal docked main bar ${width}px: tabs scroll, no overlap, icon buttons`, async ({
    page,
  }) => {
    await openMain(page, { width, screen: 'terminal' });
    await page.evaluate((titles) => {
      window.__emit('screens://title', {
        screen: 'terminal',
        title: titles[0],
      });
      window.__emit('screens://terminal-header', {
        visible: true,
        tabs: titles.map((title, i) => ({
          id: `t${i + 1}`,
          title,
          dot: i % 2 ? 'running' : 'done',
        })),
        activeId: 't1',
        voice: 'recording',
        autocomplete: true,
        polish: false,
        llmReady: true,
      });
    }, TITLES);
    const bar = page.getByTestId('docked-screen-bar');
    await expect(bar.getByRole('tab')).toHaveCount(6);
    const strip = await page.evaluate(() => {
      const el = document.querySelector(
        '[data-testid="docked-terminal-tabs"] [role="tablist"]',
      );
      return { scroll: el.scrollWidth, client: el.clientWidth };
    });
    if (width <= 900) expect(strip.scroll).toBeGreaterThan(strip.client);
    const g = await barGeometry(page, {
      title: 'span',
      strip: '[data-testid="docked-terminal-tabs"] [role="tablist"]',
      tabs: '[data-testid="docked-terminal-tabs"]',
      pop: '[data-testid="docked-screen-pop-out"]',
    });
    expect(g.title.right).toBeLessThanOrEqual(g.strip.left + 1);
    expect(g.strip.right).toBeLessThanOrEqual(g.pop.left + 1);
    expect(g.tabs.right).toBeLessThanOrEqual(g.pop.left + 1);

    await expect(bar.getByTestId('voice-state')).toContainText('Listening');
    const auto = bar.getByTestId('autocomplete-toggle');
    const polish = bar.getByTestId('polish-toggle');
    for (const button of [auto, polish]) {
      await expect(button).toHaveAttribute('title', /.+/);
      await expect(button).toHaveText('');
      await expect(button.locator('svg')).toHaveCount(1);
    }
    await expect(auto).toHaveAttribute('aria-pressed', 'true');
    await expect(polish).toHaveAttribute('aria-pressed', 'false');

    await bar.getByTestId('docked-terminal-select-t2').click();
    await expect
      .poll(() => calls(page, 'terminal_header_action'))
      .toContainEqual({
        cmd: 'terminal_header_action',
        args: { action: 'select', id: 't2' },
      });
    await barShots(page, width, `terminal-docked-bar-${width}`);
  });
}
