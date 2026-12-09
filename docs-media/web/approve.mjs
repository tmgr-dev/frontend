import { BASE, chromium, login, newContext } from './lib.mjs';
const [email, password, code] = process.argv.slice(2);
const token = await login(email, password);
const browser = await chromium.launch();
const ctx = await newContext(browser, token);
const p = await ctx.newPage();
await p.goto(`${BASE}/device?code=${code}`, { waitUntil: 'networkidle' });
await p.waitForTimeout(1000);
console.log((await p.locator('button:visible').allInnerTexts()).join(' | '));
for (const t of ['Approve', 'Allow', 'Confirm', 'Authorize']) {
  try {
    await p.getByRole('button', { name: t }).first().click({ timeout: 2000 });
    console.log('clicked', t);
    break;
  } catch {}
}
await p.waitForTimeout(1500);
await browser.close();
