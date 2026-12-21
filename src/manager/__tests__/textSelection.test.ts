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
	messages: { en: { manager: enManager } },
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

const msg = (over: Partial<ChatMessage> = {}): ChatMessage => ({
	v: 1,
	id: 'm_0123456789abcdef0123456789abcdef',
	room: { kind: 'manager', machine: 'mac-1' },
	author: { kind: 'manager', id: 'mgr' },
	ts_ms: 1_700_000_000_000,
	kind: 'text',
	body_md: 'Hello selectable world',
	...over,
});

const selectRange = (node: Node, start: number, end: number) => {
	const range = document.createRange();
	range.setStart(node, start);
	range.setEnd(node, end);
	const selection = window.getSelection()!;
	selection.removeAllRanges();
	selection.addRange(range);
	return selection;
};

describe('Desktop Manager text selection stability', () => {
	beforeEach(() => {
		(invoke as jest.Mock).mockReset().mockResolvedValue(undefined);
		window.getSelection()?.removeAllRanges();
	});

	it('defers selection action DOM mutations until pointerup and captures release outside .msgs', async () => {
		const m = msg({ body_md: 'Alpha beta gamma' });
		const mounted = mountDom('MessageList', {
			messages: [m],
			roomKey: 'room-a',
		});
		await nextTick();

		const body = mounted.el.querySelector<HTMLElement>('.txt')!;
		const wrapper = mounted.el.querySelector<HTMLElement>('.mw')!;

		body.dispatchEvent(
			new MouseEvent('pointerdown', { bubbles: true, button: 0 }),
		);
		selectRange(body.firstChild!, 0, 5);
		document.dispatchEvent(new Event('selectionchange'));
		await nextTick();

		expect(wrapper.classList.contains('has-selection')).toBe(false);
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).toBeNull();
		expect(
			mounted.el.querySelector('[aria-label="Copy selection"]'),
		).toBeNull();

		selectRange(body.firstChild!, 0, 10);
		window.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
		await nextTick();

		expect(wrapper.classList.contains('has-selection')).toBe(true);
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).not.toBeNull();
		expect(
			mounted.el.querySelector('[aria-label="Copy selection"]'),
		).not.toBeNull();

		mounted.unmount();
	});

	it('ignores mid-drag keyup and captures selection when pointerup lands on .inner whitespace inside .msgs', async () => {
		const m = msg({ body_md: 'Alpha beta gamma' });
		const mounted = mountDom('MessageList', {
			messages: [m],
			roomKey: 'room-a',
		});
		await nextTick();

		const body = mounted.el.querySelector<HTMLElement>('.txt')!;
		const inner = mounted.el.querySelector<HTMLElement>('.inner')!;
		const wrapper = mounted.el.querySelector<HTMLElement>('.mw')!;

		body.dispatchEvent(
			new MouseEvent('pointerdown', { bubbles: true, button: 0 }),
		);
		selectRange(body.firstChild!, 0, 5);
		body.dispatchEvent(
			new KeyboardEvent('keyup', { bubbles: true, key: 'Shift' }),
		);
		document.dispatchEvent(new Event('selectionchange'));
		await nextTick();

		expect(wrapper.classList.contains('has-selection')).toBe(false);
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).toBeNull();

		inner.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
		await nextTick();

		expect(wrapper.classList.contains('has-selection')).toBe(true);
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).not.toBeNull();

		mounted.unmount();
	});

	it('does not auto-scroll from ResizeObserver while a pointer drag selection is active', async () => {
		const triggers: Array<() => void> = [];
		const OriginalResizeObserver = globalThis.ResizeObserver;
		globalThis.ResizeObserver = class {
			constructor(cb: ResizeObserverCallback) {
				triggers.push(() => cb([], this as unknown as ResizeObserver));
			}
			observe() {}
			unobserve() {}
			disconnect() {}
		} as unknown as typeof ResizeObserver;

		try {
			const m = msg({ body_md: 'Draggable paragraph text' });
			const mounted = mountDom('MessageList', {
				messages: [m],
				roomKey: 'room-a',
			});
			await nextTick();

			const scroller = mounted.el.querySelector<HTMLElement>('.scroll')!;
			Object.defineProperty(scroller, 'scrollHeight', {
				configurable: true,
				value: 1200,
			});
			scroller.scrollTop = 400;

			const body = mounted.el.querySelector<HTMLElement>('.txt')!;
			body.dispatchEvent(
				new MouseEvent('pointerdown', { bubbles: true, button: 0 }),
			);

			triggers.forEach((fn) => fn());
			await nextTick();
			expect(scroller.scrollTop).toBe(400);

			window.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
			triggers.forEach((fn) => fn());
			await nextTick();
			expect(scroller.scrollTop).toBe(1200);

			mounted.unmount();
		} finally {
			globalThis.ResizeObserver = OriginalResizeObserver;
		}
	});

	it('does not open an external link when finishing a non-collapsed drag selection over it', async () => {
		const m = msg({ body_md: 'See [TMGR docs](https://tmgr.dev/docs)' });
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		await nextTick();

		const link = mounted.el.querySelector<HTMLAnchorElement>('.txt a')!;
		selectRange(link.firstChild!, 0, 4);
		const event = new MouseEvent('click', { bubbles: true, cancelable: true });
		link.dispatchEvent(event);
		await nextTick();

		expect(event.defaultPrevented).toBe(true);
		expect(invoke).not.toHaveBeenCalledWith(
			'manager_open_external_url',
			expect.anything(),
		);
		mounted.unmount();
	});
});

describe('manager.css WKWebView text selection rules', () => {
	const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');

	it('keeps chrome and controls non-selectable with webkit prefix', () => {
		expect(css).toMatch(
			/\.manager \.side[\s\S]*?-webkit-user-select:\s*none;\s*user-select:\s*none;/,
		);
		expect(css).toMatch(
			/\.manager \.meta[\s\S]*?-webkit-user-select:\s*none;\s*user-select:\s*none;/,
		);
		expect(css).toMatch(
			/\.manager \.blk-copy\s*\{[^}]*-webkit-user-select:\s*none;[^}]*user-select:\s*none;/,
		);
		expect(css).toMatch(
			/\.manager \.tools summary\s*\{[^}]*-webkit-user-select:\s*none;[^}]*user-select:\s*none;/,
		);
	});

	it('makes message bubbles, text bodies, and reader body explicitly selectable without setting user-select: none on message list ancestors', () => {
		expect(css).toMatch(
			/\.manager \.bubble[\s\S]*?-webkit-user-select:\s*text;\s*user-select:\s*text;/,
		);
		expect(css).toMatch(/\.manager \.txt\s*\{[^}]*cursor:\s*text;/);
		expect(css).not.toMatch(
			/\.manager(?:\s+\.(?:msgs|scroll|inner|mw|msg|bubble))?\s*\{[^}]*user-select:\s*none;/,
		);
	});
});
