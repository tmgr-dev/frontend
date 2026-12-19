/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import { renderBody } from '../format';
import type { ChatMessage } from '../types';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const dir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(dir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === './trust/trustHelpers')
		return require('../components/trust/trustHelpers');
	if (id === '../types') return require('../types');
	if (id === '../scrollLogic') return require('../scrollLogic');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: enManager }, ru: { manager: ruManager } },
});

const mountDom = (name: string, props: Record<string, unknown>) => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load(name), props) }).use(i18n);
	app.mount(el);
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const T0 = new Date(2026, 10, 21, 9, 15).getTime();
const mgrRoom = { kind: 'manager' as const, machine: 'mac' };

const msg = (over: Partial<ChatMessage> = {}): ChatMessage => ({
	v: 1,
	id: 'm1',
	room: mgrRoom,
	author: { kind: 'manager', id: 'mgr' },
	kind: 'text',
	body_md: 'hello',
	ts_ms: T0,
	...over,
});

describe('MessageBubble footer actions & Expand button', () => {
	it.each(['manager', 'owner'] as const)(
		'places .macts inline inside .meta next to <time> for %s messages',
		(kind) => {
			const onExpand = jest.fn();
			const m = msg({
				id: `m-${kind}`,
				author: { kind, id: kind },
				body_md: 'Long table message',
			});
			const mounted = mountDom('MessageBubble', {
				message: m,
				html: renderBody(m.body_md),
				onExpand,
			});

			const meta = mounted.el.querySelector('.meta')!;
			const macts = meta.querySelector('.macts');
			expect(meta.querySelector('time')).not.toBeNull();
			expect(macts).not.toBeNull();
			expect(mounted.el.querySelector('.mw > .macts')).toBeNull();

			const expandBtn = macts!.querySelector<HTMLButtonElement>(
				'button[aria-label="Expand message"]',
			);
			expect(expandBtn).not.toBeNull();
			expect(expandBtn!.getAttribute('title')).toBe('Expand message');

			expandBtn!.click();
			expect(onExpand).toHaveBeenCalledWith(m);
			mounted.unmount();
		},
	);

	it('hides Expand on decision and secret_drop messages', () => {
		const decision = msg({ id: 'd1', kind: 'decision', body_md: 'Choose' });
		const m1 = mountDom('MessageBubble', { message: decision });
		expect(
			m1.el.querySelector('button[aria-label="Expand message"]'),
		).toBeNull();
		m1.unmount();

		const secret = msg({
			id: 's1',
			body_md: '',
			secret_drop: {
				v: 1,
				content_kind: 'text',
				expires_at_ms: T0 + 60_000,
				cap_sha256: 'abc',
			},
		});
		const m2 = mountDom('MessageBubble', { message: secret });
		expect(
			m2.el.querySelector('button[aria-label="Expand message"]'),
		).toBeNull();
		m2.unmount();
	});

	it('forwards expand event through MessageList', () => {
		const onExpand = jest.fn();
		const m = msg({ id: 'list-1', body_md: 'Table content' });
		const mounted = mountDom('MessageList', {
			messages: [m],
			bodyHtml: { [m.id]: renderBody(m.body_md) },
			roomKey: 'manager:mac',
			onExpand,
		});

		mounted.el
			.querySelector<HTMLButtonElement>('button[aria-label="Expand message"]')!
			.click();
		expect(onExpand).toHaveBeenCalledWith(m);
		mounted.unmount();
	});
});

describe('MessageReaderDialog', () => {
	const richBody = [
		'| Name | Value |',
		'| --- | --- |',
		'| Alpha | 123 |',
		'',
		'```ts',
		'const x = 1;',
		'```',
		'',
		'See [docs](https://example.com)',
	].join('\n');

	it('renders formatted tables, code blocks, links, and attachments metadata', () => {
		const m = msg({
			id: 'rich-1',
			body_md: richBody,
			attachments: [
				{ name: 'report.csv', mime: 'text/csv', size: 2048, sha256: 'abc' },
			],
		});
		const mounted = mountDom('MessageReaderDialog', {
			message: m,
			html: renderBody(m.body_md),
		});

		const dialog = mounted.el.querySelector<HTMLElement>('[role="dialog"]')!;
		expect(dialog.getAttribute('aria-modal')).toBe('true');
		expect(dialog.getAttribute('aria-labelledby')).toBe('mgr-reader-title');
		expect(dialog.querySelector('#mgr-reader-title')?.textContent).toBe(
			'Manager',
		);
		expect(dialog.querySelector('table th')?.textContent).toBe('Name');
		expect(dialog.querySelector('table td')?.textContent).toBe('Alpha');
		expect(dialog.querySelector('pre code')?.textContent).toContain(
			'const x = 1;',
		);
		expect(dialog.querySelector('.blk-copy')).not.toBeNull();
		const wrapBtn = dialog.querySelector<HTMLButtonElement>('.blk-wrap');
		expect(wrapBtn).not.toBeNull();
		expect(wrapBtn!.closest('.blk')!.classList.contains('blk-wrapped')).toBe(
			false,
		);
		wrapBtn!.click();
		expect(wrapBtn!.closest('.blk')!.classList.contains('blk-wrapped')).toBe(
			true,
		);
		expect(dialog.querySelector('a')?.getAttribute('href')).toBe(
			'https://example.com',
		);
		expect(dialog.querySelector('.atts .file b')?.textContent).toBe(
			'report.csv',
		);
		expect(dialog.querySelector('.atts .file small')?.textContent).toBe('2 KB');
		mounted.unmount();
	});

	it('renders plain text when html is not provided', () => {
		const m = msg({ id: 'plain-1', body_md: 'Line 1\nLine 2' });
		const mounted = mountDom('MessageReaderDialog', { message: m });
		expect(mounted.el.querySelector('.txt.plain')?.textContent).toBe(
			'Line 1\nLine 2',
		);
		mounted.unmount();
	});

	it('emits copy with raw markdown and flashes Copied feedback', async () => {
		const onCopy = jest.fn();
		const m = msg({ id: 'copy-1', body_md: richBody });
		const mounted = mountDom('MessageReaderDialog', {
			message: m,
			html: renderBody(m.body_md),
			onCopy,
		});

		const copyBtn =
			mounted.el.querySelector<HTMLButtonElement>('button.reader-copy')!;
		expect(copyBtn.textContent?.trim()).toBe('Copy');
		copyBtn.click();
		await nextTick();
		expect(onCopy).toHaveBeenCalledWith(richBody);
		expect(copyBtn.textContent?.trim()).toBe('Copied');
		mounted.unmount();
	});

	it('closes via close button, backdrop click, and Escape key, restoring focus to opener', () => {
		const opener = document.createElement('button');
		opener.textContent = 'Open';
		document.body.appendChild(opener);
		opener.focus();
		expect(document.activeElement).toBe(opener);

		const onClose = jest.fn();
		const m = msg({ id: 'close-1', body_md: 'Hello' });
		const mounted = mountDom('MessageReaderDialog', {
			message: m,
			html: renderBody(m.body_md),
			onClose,
		});

		const closeBtn = mounted.el.querySelector<HTMLButtonElement>(
			'button.reader-close',
		)!;
		expect(document.activeElement).toBe(closeBtn);

		const dialog = mounted.el.querySelector<HTMLElement>('.reader-dialog')!;
		dialog.click();
		expect(onClose).not.toHaveBeenCalled();

		const overlay = mounted.el.querySelector<HTMLElement>('.trust-overlay')!;
		overlay.click();
		expect(onClose).toHaveBeenCalledTimes(1);

		closeBtn.click();
		expect(onClose).toHaveBeenCalledTimes(2);

		dialog.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
		);
		expect(onClose).toHaveBeenCalledTimes(3);

		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		expect(onClose).toHaveBeenCalledTimes(4);

		mounted.unmount();
		expect(document.activeElement).toBe(opener);
		opener.remove();
	});
});

describe('manager.css layout and i18n rules', () => {
	const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');

	it('widens message column and agent bubble by 25% with responsive bounds and inline footer actions', () => {
		expect(css).toMatch(/\.manager \.inner\s*\{[^}]*max-width:\s*900px;/);
		expect(css).toMatch(/\.manager \.cin\s*\{[^}]*max-width:\s*900px;/);
		expect(css).toMatch(
			/\.manager \.bubble\.abub\s*\{[^}]*max-width:\s*min\(100%,\s*800px\);/,
		);
		expect(css).toMatch(
			/\.manager \.txt table,\s*\.manager \.bubble table\s*\{[^}]*overflow-x:\s*auto;/,
		);
		expect(css).toMatch(/\.manager \.macts\s*\{[^}]*display:\s*inline-flex;/);
		expect(css).not.toMatch(/\.manager \.macts\s*\{[^}]*position:\s*absolute;/);
		expect(css).toMatch(
			/\.manager \.trust-dialog\.reader-dialog\s*\{[^}]*width:\s*min\(90vw,\s*1200px/,
		);
		expect(css).toMatch(
			/\.manager \.trust-dialog\.reader-dialog\s*\{[^}]*height:\s*min\(85vh/,
		);
	});

	it('provides en and ru i18n strings for Expand and Close', () => {
		expect(enManager.messages.expand).toBeTruthy();
		expect(enManager.messages.closeReader).toBeTruthy();
		expect(ruManager.messages.expand).toBeTruthy();
		expect(ruManager.messages.closeReader).toBeTruthy();
	});
});
