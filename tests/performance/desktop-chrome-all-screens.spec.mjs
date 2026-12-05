import { expect, test } from '@playwright/test';
import { desktopPage } from './desktopShell.mjs';

const MAC_UA =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36';
const MAC = { platform: 'MacIntel', userAgent: MAC_UA };

const SHOTS = process.env.TM1247_SHOTS;

const SCREENS = [
  { name: 'tasks', path: '/demo/board' },
  { name: 'pages', path: '/demo/pages' },
  { name: 'more', path: '/stats' },
  { name: 'manager', path: '/demo/board', docked: 'manager' },
  { name: 'decisions', path: '/demo/board', docked: 'decisions' },
  { name: 'outbox', path: '/demo/board', docked: 'outbox' },
  { name: 'terminal', path: '/demo/board', docked: 'terminal' },
];

const CONTROLS = ['Close', 'Minimize', 'Maximize'];

const open = async (page, { path, docked }, width) => {
  await desktopPage(page, { taskCount: 3 }, { platform: MAC });
  await page.setViewportSize({ width, height: 700 });
  if (docked)
    await page.addInitScript((screen) => {
      const inner = window.__TAURI_INTERNALS__.invoke;
      window.__TAURI_INTERNALS__.invoke = (c, a, o) =>
        c === 'screens_active' ? Promise.resolve(screen) : inner(c, a, o);
    }, docked);
  await page.goto(path);
  await expect(page.getByTestId('desktop-rail')).toBeVisible();
  if (docked) await expect(page.getByTestId('docked-screen-bar')).toBeVisible();
  if (!docked)
    await expect(page.locator('footer.statusbar-offset')).toBeVisible();
};

for (const width of [1400, 900]) {
  for (const screen of SCREENS) {
    test(`${screen.name} ${width}px: bottom bar and window controls`, async ({
      page,
    }) => {
      await open(page, screen, width);

      if (SHOTS) {
        for (const theme of ['light', 'dark']) {
          await page.evaluate(
            (t) =>
              document.documentElement.classList.toggle('dark', t === 'dark'),
            theme,
          );
          await page.screenshot({
            path: `${SHOTS}/${screen.name}-${width}-${theme}.png`,
          });
        }
      }

      if (!screen.docked) {
        const footer = await page
          .locator('footer.statusbar-offset')
          .boundingBox();
        expect(footer.y + footer.height).toBeGreaterThan(698);
        expect(footer.width).toBeGreaterThan(200);
      }

      for (const title of CONTROLS) {
        const buttons = page.locator(`button[title="${title}"]`);
        await expect(buttons.first()).toBeVisible();
        const states = await buttons.evaluateAll((els) =>
          els.map((el) => {
            const r = el.getBoundingClientRect();
            const clear = [0.1, 0.5, 0.9].every((k) => {
              const hit = document.elementFromPoint(
                r.left + r.width * k,
                r.top + r.height / 2,
              );
              return el === hit || el.contains(hit);
            });
            return clear && r.left >= 0 && r.right <= window.innerWidth;
          }),
        );
        expect(states, `${title} controls`).toEqual(states.map(() => true));
      }
    });
  }
}
