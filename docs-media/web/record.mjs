import fs from 'fs';
import path from 'path';
import { BASE, VIEWPORT, chromium, newContext } from './lib.mjs';

const [planPath, statePath, outDir] = process.argv.slice(2);
const plan = JSON.parse(fs.readFileSync(planPath, 'utf8'));
const token = fs.readFileSync(statePath + '.token', 'utf8');
fs.mkdirSync(outDir, { recursive: true });

const CURSOR = `
(() => {
	const add = () => {
		if (document.getElementById('__cur')) return;
		const c = document.createElement('div');
		c.id = '__cur';
		c.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;width:22px;height:22px;left:0;top:0;transition:transform 0.05s linear;background:url("data:image/svg+xml;utf8,<svg xmlns=%27http://www.w3.org/2000/svg%27 width=%2722%27 height=%2722%27 viewBox=%270 0 22 22%27><path d=%27M3 2l14 8-6 2 4 7-3 1-4-7-5 4z%27 fill=%27white%27 stroke=%27black%27 stroke-width=%271.4%27/></svg>") no-repeat';
		document.documentElement.appendChild(c);
		addEventListener('mousemove', (e) => { c.style.transform = 'translate(' + e.clientX + 'px,' + e.clientY + 'px)'; }, true);
	};
	if (document.documentElement) add(); else addEventListener('DOMContentLoaded', add);
	new MutationObserver(add).observe(document, { childList: true, subtree: true });
})();`;

const locate = (p, t) => {
  if (t.placeholder) return p.getByPlaceholder(t.placeholder).first();
  if (t.role)
    return p
      .getByRole(t.role, { name: t.name, exact: t.exact ?? true })
      .first();
  if (t.label) return p.getByLabel(t.label).first();
  if (t.css) return p.locator(t.css).nth(t.nth ?? 0);
  return p.getByText(t.text, { exact: t.exact ?? true }).first();
};

const browser = await chromium.launch();
const ctx = await newContext(browser, token, {
  storageState: statePath,
  recordVideo: { dir: outDir, size: VIEWPORT },
});
await ctx.addInitScript(CURSOR);
await ctx.clock.setFixedTime(new Date(plan.clock));
const created = Date.now();
const p = await ctx.newPage();
await p.goto(BASE + plan.start, { waitUntil: 'networkidle' });
await p.mouse.move(VIEWPORT.width * 0.7, VIEWPORT.height * 0.5);
await p.waitForTimeout(800);
const t0 = Date.now();
const now = () => (Date.now() - t0) / 1000;
const actual = [];

async function move(t, steps = 25) {
  const el = locate(p, t);
  await el.scrollIntoViewIfNeeded({ timeout: 8000 });
  const b = await el.boundingBox();
  await p.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps });
  return el;
}

async function run(step) {
  if (step.goto) {
    await p.goto(BASE + step.goto, { waitUntil: 'networkidle' });
    await p.mouse.move(VIEWPORT.width * 0.7, VIEWPORT.height * 0.5);
  } else if (step.click) {
    const el = await move(step.click);
    await p.waitForTimeout(250);
    await el.click();
  } else if (step.fill) {
    const el = await move(step.fill);
    await el.click();
    await el.pressSequentially(step.fill.value, { delay: 35 });
  } else if (step.select) {
    const el = await move(step.select);
    await p.waitForTimeout(250);
    await el.selectOption(step.select.option);
  } else if (step.hover) {
    await move(step.hover);
  } else if (step.press) {
    await p.keyboard.press(step.press);
  } else if (step.scroll) {
    await p.mouse.wheel(0, step.scroll);
  }
  await p.waitForTimeout(step.pause ?? 500);
}

for (const sc of plan.scenes) {
  const startAt = Math.max(sc.start, now());
  await p.waitForTimeout(Math.max(0, (startAt - now()) * 1000));
  actual.push({ start: now(), audio_pad: sc.audio_pad });
  for (const s of sc.steps ?? []) {
    try {
      await run(s);
    } catch (e) {
      await p.screenshot({
        path: path.join(outDir, 'failed.png'),
        fullPage: true,
      });
      throw e;
    }
  }
  await p.waitForTimeout(
    Math.max(0, (actual.at(-1).start + sc.length - now()) * 1000),
  );
}
await p.waitForTimeout(600);
const total = now();
const video = await p.video().path();
await ctx.close();
await browser.close();
fs.writeFileSync(
  path.join(outDir, 'actual.json'),
  JSON.stringify({ trim: (t0 - created) / 1000, total, scenes: actual, video }),
);
