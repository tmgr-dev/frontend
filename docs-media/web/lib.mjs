import { chromium } from 'playwright';

export const BASE = process.env.DOCS_MEDIA_UI ?? 'http://localhost:5184';
export const API = process.env.DOCS_MEDIA_API ?? 'http://localhost:8142/api';
export const VIEWPORT = { width: 1600, height: 900 };

export async function login(email, password) {
  const r = await fetch(`${API}/auth/login`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ email, password }),
  });
  return (await r.json()).data.token;
}

export async function api(token, method, path, body) {
  const r = await fetch(`${API}${path}`, {
    method,
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${token}`,
    },
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  return { status: r.status, data: text ? JSON.parse(text) : null };
}

export async function settle(p, texts) {
  for (const t of texts) {
    try {
      await p
        .getByRole('button', { name: t, exact: true })
        .first()
        .click({ timeout: 4000 });
      await p.waitForTimeout(400);
    } catch {}
  }
}

export async function newContext(browser, token, extra = {}) {
  const ctx = await browser.newContext({
    viewport: VIEWPORT,
    colorScheme: 'dark',
    ...extra,
  });
  await ctx.addInitScript((t) => {
    localStorage.setItem('token', JSON.stringify({ token: t }));
    localStorage.setItem(
      'tmgr:consent:v1',
      JSON.stringify({
        analytics: 'denied',
        updatedAt: '2026-01-15T10:00:00.000Z',
      }),
    );
    localStorage.setItem(
      'tmgr:telemetry:consent',
      JSON.stringify({ on: false, generation: 1 }),
    );
  }, token);
  return ctx;
}

export { chromium };
