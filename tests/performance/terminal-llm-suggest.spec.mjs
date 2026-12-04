import { expect, test } from '@playwright/test';

const SESSION = {
  id: 's1',
  name: 'Shell 1',
  cwd: '/work',
  state: { kind: 'working', sinceMs: 0, detail: null },
  createdMs: 0,
  program: [],
  shell: null,
};

const installTauri = ({ session }) => {
  window.__session = session;
  window.__inputs = [];
  window.__llmCalls = [];
  window.__frameIndex = 0;
  let callbackId = 0;
  window.__TAURI_INTERNALS__ = {
    transformCallback(callback) {
      callbackId += 1;
      window[`__callback${callbackId}`] = callback;
      return callbackId;
    },
    unregisterCallback(id) {
      delete window[`__callback${id}`];
    },
    invoke: async (command, args = {}) => {
      switch (command) {
        case 'shell_caps':
          return { shell: true, programStatus: false };
        case 'shell_machines':
          return [
            { id: 'local', name: 'This machine', local: true, enabled: true },
          ];
        case 'shell_list':
          return [window.__session];
        case 'shell_attach':
          window.__frameChannel = args.onFrame.id;
          return { handle: 'h1', session: window.__session };
        case 'shell_input':
          window.__inputs.push(args.data);
          return null;
        case 'terminal_llm_suggest':
          window.__llmCalls.push(args);
          return 'git status'.startsWith(args.line) ? 'git status' : null;
        case 'manager_stt_settings_get':
          return { llm: { enabled: true, suggestCommands: true } };
        case 'plugin:event|listen':
          return 1;
        default:
          return null;
      }
    },
  };
};

const pushFrame = (page, message) =>
  page.evaluate((message) => {
    const index = window.__frameIndex;
    window.__frameIndex += 1;
    window[`__callback${window.__frameChannel}`]({ index, message });
  }, message);

test('an LLM ghost appears after a typing pause and Enter does not run it', async ({
  page,
}) => {
  await page.addInitScript(installTauri, { session: SESSION });
  await page.goto('/terminal.html');
  await page.getByText('Shell 1', { exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => typeof window.__frameChannel))
    .toBe('number');

  await pushFrame(page, { type: 'data', seq: 1, data: '$ git st' });
  await pushFrame(page, {
    type: 'shell',
    state: {
      integration: true,
      atPrompt: true,
      inputLine: 'git st',
      cwd: '/work',
    },
  });

  await expect
    .poll(() => page.evaluate(() => window.__llmCalls.length), {
      timeout: 5000,
    })
    .toBe(1);
  await expect(page.locator('.xterm-decoration-container')).toContainText(
    'atus',
  );

  await page.locator('.xterm').first().click();
  await page.keyboard.press('Enter');
  await expect.poll(() => page.evaluate(() => window.__inputs)).toEqual(['\r']);
  await expect(page.locator('.xterm-decoration-container')).not.toContainText(
    'atus',
  );
});
