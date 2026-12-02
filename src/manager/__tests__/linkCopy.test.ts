/**
 * @jest-environment jsdom
 */
import { invoke } from '@tauri-apps/api/core';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import {
	addCopyButtons,
	addLinkCopyButtons,
	copyBlockText,
	flashLinkCopied,
	handleLinkCopyClick,
	isHttpLinkUrl,
	renderBody,
} from '../format';
import { readMessageSelection } from '../quoteSelection';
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

const makeI18n = (locale: 'en' | 'ru' = 'en') =>
	createI18n({
		legacy: true,
		locale,
		fallbackLocale: 'en',
		missingWarn: false,
		fallbackWarn: false,
		messages: { en: { manager: enManager }, ru: { manager: ruManager } },
	});

const mountDom = (
	name: string,
	props: Record<string, unknown>,
	locale: 'en' | 'ru' = 'en',
) => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load(name), props) }).use(
		makeI18n(locale),
	);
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
	id: 'm_0123456789abcdef0123456789abcdef',
	room: mgrRoom,
	author: { kind: 'manager', id: 'mgr' },
	kind: 'text',
	body_md: 'hello',
	ts_ms: T0,
	...over,
});

const flushMicrotasks = async () => {
	await Promise.resolve();
	await Promise.resolve();
};

const LABELS = { copy: 'Copy link', copied: 'Link copied' };

describe('isHttpLinkUrl and addLinkCopyButtons', () => {
	it('accepts http and https URLs with hostnames and rejects all other schemes', () => {
		for (const ok of [
			'https://tmgr.dev/docs',
			'http://localhost:3000/api?a=1&b=2#top',
			'https://example.com/path/to/page',
		]) {
			expect(isHttpLinkUrl(ok)).toBe(true);
		}
		for (const bad of [
			'',
			'   ',
			'http://',
			'https://',
			'mailto:hi@tmgr.dev',
			'javascript:alert(1)',
			'data:text/html,<script>alert(1)</script>',
			'file:///etc/passwd',
			'tmgr://task/11563',
			'/relative/path',
			'#anchor',
		]) {
			expect(isHttpLinkUrl(bad)).toBe(false);
		}
	});

	it('attaches an inline copy button right after markdown links and bare autolinks', () => {
		const md =
			'Check [TMGR](https://tmgr.dev/docs) and http://localhost:3000/health?ok=1&v=2 today.';
		const root = document.createElement('div');
		root.innerHTML = addLinkCopyButtons(renderBody(md), LABELS);

		const links = Array.from(root.querySelectorAll<HTMLAnchorElement>('a'));
		const buttons = Array.from(
			root.querySelectorAll<HTMLButtonElement>('button.link-copy-btn'),
		);
		expect(links).toHaveLength(2);
		expect(buttons).toHaveLength(2);

		expect(links[0].querySelector('button')).toBeNull();
		expect(links[0].nextElementSibling).toBe(buttons[0]);
		expect(buttons[0].getAttribute('type')).toBe('button');
		expect(buttons[0].getAttribute('data-copy-href')).toBe(
			'https://tmgr.dev/docs',
		);
		expect(buttons[0].getAttribute('aria-label')).toBe('Copy link');
		expect(buttons[0].getAttribute('title')).toBe('Copy link');
		expect(buttons[0].textContent).toBe('');

		expect(links[1].nextElementSibling).toBe(buttons[1]);
		expect(buttons[1].getAttribute('data-copy-href')).toBe(
			'http://localhost:3000/health?ok=1&v=2',
		);
		expect(buttons[1].textContent).toBe('');
	});

	it('is idempotent when called more than once', () => {
		const once = addLinkCopyButtons(
			renderBody('[a](https://example.com)'),
			LABELS,
		);
		const twice = addLinkCopyButtons(once, LABELS);
		const root = document.createElement('div');
		root.innerHTML = twice;
		expect(root.querySelectorAll('button.link-copy-btn')).toHaveLength(1);
	});

	it('excludes non-http links (mailto, javascript, data, relative, tmgr) and links inside pre', () => {
		const raw =
			'<p>' +
			'<a href="mailto:hi@tmgr.dev">mail</a> ' +
			'<a href="javascript:alert(1)">js</a> ' +
			'<a href="data:text/html,hi">data</a> ' +
			'<a href="/settings">rel</a> ' +
			'<a href="#top">hash</a> ' +
			'<a href="#" class="tmgr-chip" data-tmgr="tmgr://task/11563">TM-1190</a>' +
			'</p>' +
			'<pre><a href="https://example.com/in-pre">pre</a></pre>';
		const root = document.createElement('div');
		root.innerHTML = addLinkCopyButtons(raw, LABELS);
		expect(root.querySelectorAll('button.link-copy-btn')).toHaveLength(0);
	});

	it('safely escapes adversarial href characters in data-copy-href with zero XSS', () => {
		const adversarial =
			'https://example.com/?q=" onclick="alert(1)&x=<script>alert(2)</script>';
		const raw = `<a href="https://example.com/?q=&quot; onclick=&quot;alert(1)&amp;x=&lt;script&gt;alert(2)&lt;/script&gt;">link</a>`;
		const html = addLinkCopyButtons(raw, LABELS);
		const root = document.createElement('div');
		root.innerHTML = html;

		expect(root.querySelector('script')).toBeNull();
		expect(root.querySelector('[onclick]')).toBeNull();
		const btn = root.querySelector<HTMLButtonElement>('button.link-copy-btn')!;
		expect(btn).not.toBeNull();
		expect(btn.getAttribute('data-copy-href')).toBe(adversarial);
	});

	it('swaps icon state to copied for 1.5 s and restarts timer on repeat clicks', () => {
		jest.useFakeTimers();
		try {
			const root = document.createElement('div');
			root.innerHTML = addLinkCopyButtons(
				renderBody('[docs](https://tmgr.dev/docs)'),
				LABELS,
			);
			const btn = root.querySelector<HTMLButtonElement>(
				'button.link-copy-btn',
			)!;

			flashLinkCopied(btn);
			expect(btn.classList.contains('copied')).toBe(true);
			expect(btn.getAttribute('aria-label')).toBe('Link copied');
			expect(btn.getAttribute('title')).toBe('Link copied');
			expect(btn.textContent).toBe('');

			jest.advanceTimersByTime(1000);
			flashLinkCopied(btn);
			jest.advanceTimersByTime(1499);
			expect(btn.classList.contains('copied')).toBe(true);

			jest.advanceTimersByTime(1);
			expect(btn.classList.contains('copied')).toBe(false);
			expect(btn.getAttribute('aria-label')).toBe('Copy link');
			expect(btn.getAttribute('title')).toBe('Copy link');
		} finally {
			jest.useRealTimers();
		}
	});
});

describe('MessageBubble and MessageReaderDialog inline link copy', () => {
	const setClipboard = (value: unknown) =>
		Object.defineProperty(navigator, 'clipboard', {
			value,
			configurable: true,
		});

	beforeEach(() => {
		jest.useFakeTimers();
		(invoke as jest.Mock).mockReset().mockResolvedValue(undefined);
	});

	afterEach(() => {
		setClipboard(undefined);
		jest.useRealTimers();
	});

	it.each(['owner', 'manager'] as const)(
		'copies link href and flashes checkmark in %s MessageBubble without opening external browser',
		async (kind) => {
			const writeText = jest.fn().mockResolvedValue(undefined);
			setClipboard({ writeText });
			const m = msg({
				id: `m-${kind}`,
				author: { kind, id: kind },
				body_md:
					'Open [PR](https://github.com/tmgr-dev/frontend/pull/1?x=1&y=2) or mail [us](mailto:hi@tmgr.dev)',
			});
			const mounted = mountDom('MessageBubble', {
				message: m,
				html: renderBody(m.body_md),
			});

			const buttons = mounted.el.querySelectorAll<HTMLButtonElement>(
				'button.link-copy-btn',
			);
			expect(buttons).toHaveLength(1);
			const btn = buttons[0];
			expect(btn.getAttribute('data-copy-href')).toBe(
				'https://github.com/tmgr-dev/frontend/pull/1?x=1&y=2',
			);

			const clickEv = new MouseEvent('click', {
				bubbles: true,
				cancelable: true,
			});
			const stopSpy = jest.spyOn(clickEv, 'stopPropagation');
			btn.dispatchEvent(clickEv);
			await flushMicrotasks();

			expect(clickEv.defaultPrevented).toBe(true);
			expect(stopSpy).toHaveBeenCalled();
			expect(writeText).toHaveBeenCalledWith(
				'https://github.com/tmgr-dev/frontend/pull/1?x=1&y=2',
			);
			expect(invoke).not.toHaveBeenCalledWith(
				'manager_open_external_url',
				expect.anything(),
			);
			expect(btn.classList.contains('copied')).toBe(true);
			expect(btn.getAttribute('aria-label')).toBe('Link copied');

			jest.advanceTimersByTime(1500);
			expect(btn.classList.contains('copied')).toBe(false);
			expect(btn.getAttribute('aria-label')).toBe('Copy link');

			const link = mounted.el.querySelector<HTMLAnchorElement>('.txt a[href]')!;
			const linkEv = new MouseEvent('click', {
				bubbles: true,
				cancelable: true,
			});
			link.dispatchEvent(linkEv);
			await flushMicrotasks();
			expect(invoke).toHaveBeenCalledWith('manager_open_external_url', {
				url: 'https://github.com/tmgr-dev/frontend/pull/1?x=1&y=2',
			});

			mounted.unmount();
		},
	);

	it('renders and copies links inside MessageReaderDialog (Full-Message Expand modal)', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		setClipboard({ writeText });
		const m = msg({
			id: 'm-reader',
			body_md: 'Docs: https://tmgr.dev/docs and [app](http://localhost:8080)',
		});
		const mounted = mountDom('MessageReaderDialog', {
			message: m,
			html: renderBody(m.body_md),
		});

		const buttons = Array.from(
			mounted.el.querySelectorAll<HTMLButtonElement>('button.link-copy-btn'),
		);
		expect(buttons).toHaveLength(2);

		buttons[1].click();
		await flushMicrotasks();
		expect(writeText).toHaveBeenCalledWith('http://localhost:8080');
		expect(buttons[1].classList.contains('copied')).toBe(true);
		expect(invoke).not.toHaveBeenCalledWith(
			'manager_open_external_url',
			expect.anything(),
		);

		mounted.unmount();
	});

	it('uses Russian i18n labels when locale is ru', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		setClipboard({ writeText });
		const m = msg({
			id: 'm-ru',
			body_md: 'Ссылка: https://tmgr.dev',
		});
		const mounted = mountDom(
			'MessageBubble',
			{ message: m, html: renderBody(m.body_md) },
			'ru',
		);

		const btn = mounted.el.querySelector<HTMLButtonElement>(
			'button.link-copy-btn',
		)!;
		expect(btn.getAttribute('aria-label')).toBe(ruManager.messages.copyLink);
		expect(btn.getAttribute('title')).toBe(ruManager.messages.copyLink);

		btn.click();
		await flushMicrotasks();
		expect(btn.getAttribute('aria-label')).toBe(ruManager.messages.linkCopied);
		expect(btn.getAttribute('title')).toBe(ruManager.messages.linkCopied);
		mounted.unmount();
	});

	it('ignores tampered non-http data-copy-href in handleLinkCopyClick', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		setClipboard({ writeText });
		const btn = document.createElement('button');
		btn.className = 'link-copy-btn';
		btn.setAttribute('data-copy-href', 'javascript:alert(1)');
		const ev = new MouseEvent('click', { bubbles: true, cancelable: true });
		Object.defineProperty(ev, 'target', { value: btn });

		expect(handleLinkCopyClick(ev)).toBe(true);
		await flushMicrotasks();
		expect(writeText).not.toHaveBeenCalled();
	});
});

describe('Selection, Quote, CSS, and i18n hygiene', () => {
	it('does not leak button text or icon artifacts into Quote Selection', async () => {
		const m = msg({
			body_md: 'Before [TMGR docs](https://tmgr.dev/docs) after.',
		});
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		await nextTick();

		const txt = mounted.el.querySelector<HTMLElement>('.txt')!;
		const p = txt.querySelector('p')!;
		const range = document.createRange();
		range.setStart(p.firstChild!, 0);
		range.setEnd(p.lastChild!, (p.lastChild!.textContent ?? '').length);
		const selection = window.getSelection()!;
		selection.removeAllRanges();
		selection.addRange(range);

		const picked = readMessageSelection(mounted.el, selection, 'manager:mac');
		expect(picked).toEqual({
			messageId: m.id,
			roomKey: 'manager:mac',
			text: 'Before TMGR docs after.',
		});

		selection.removeAllRanges();
		mounted.unmount();
	});

	it('strips link copy buttons when copying a blockquote via copyBlockText', () => {
		const root = document.createElement('div');
		root.innerHTML = addLinkCopyButtons(
			addCopyButtons(renderBody('> Check [docs](https://tmgr.dev/docs) now'), {
				copy: 'Copy',
				copied: 'Copied',
			}),
			LABELS,
		);
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe('Check docs now');
	});

	it('applies user-select: none to .link-copy-btn and provides en/ru i18n strings', () => {
		const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');
		expect(css).toMatch(
			/\.manager \.link-copy-btn\s*\{[^}]*-webkit-user-select:\s*none;[^}]*user-select:\s*none;/,
		);
		expect(css).toMatch(
			/\.manager \.txt :is\([^)]*\.link-copy-btn,\s*\.link-copy-btn \*[^)]*\)/,
		);
		expect(enManager.messages.copyLink).toBeTruthy();
		expect(enManager.messages.linkCopied).toBeTruthy();
		expect(ruManager.messages.copyLink).toBeTruthy();
		expect(ruManager.messages.linkCopied).toBeTruthy();
	});
});
