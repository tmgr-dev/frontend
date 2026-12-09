import fs from 'fs';
import { BASE, chromium, login, newContext, settle } from './lib.mjs';

const [email, password, statePath] = process.argv.slice(2);
const token = await login(email, password);
const browser = await chromium.launch();
const ctx = await newContext(browser, token);
const p = await ctx.newPage();
await p.goto(`${BASE}/settings/personas`, { waitUntil: 'networkidle' });
await p.waitForTimeout(1500);
await settle(p, ['No, thanks', 'Decline']);
await p.waitForTimeout(500);
try {
  await p.getByText('Developer with AI agents').click({ timeout: 4000 });
  await p.getByRole('button', { name: 'Continue', exact: true }).click();
  await p.waitForTimeout(1500);
} catch {}
await settle(p, ['Not now']);
try {
  await p.getByText('Skip tour', { exact: true }).click({ timeout: 2500 });
} catch {}
try {
  await p
    .getByRole('button', { name: 'Close', exact: true })
    .first()
    .click({ timeout: 1500 });
} catch {}
await p.goto(`${BASE}/settings/personas`, { waitUntil: 'networkidle' });
await p.waitForTimeout(1500);
await p.screenshot({ path: statePath + '.png' });
await ctx.storageState({ path: statePath });
fs.writeFileSync(statePath + '.token', token);
await browser.close();
