/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, reactive, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import {
	FLOATING_DATE_HIDE_MS,
	findTopVisibleMessageTs,
	formatFloatingDate,
} from '../floatingDate';
import type { ChatMessage } from '../types';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const localTs = (
	year: number,
	monthIndex: number,
	day: number,
	hour = 12,
	minute = 0,
	second = 0,
	ms = 0,
): number =>
	new Date(year, monthIndex, day, hour, minute, second, ms).getTime();

describe('formatFloatingDate', () => {
	const now = localTs(2026, 11, 10, 15, 30, 0);

	it('returns null for messages from today including day boundaries', () => {
		expect(
			formatFloatingDate(localTs(2026, 11, 10, 0, 0, 0, 0), now),
		).toBeNull();
		expect(formatFloatingDate(localTs(2026, 11, 10, 14, 0, 0), now)).toBeNull();
		expect(
			formatFloatingDate(localTs(2026, 11, 10, 23, 59, 59, 999), now),
		).toBeNull();
	});

	it('returns Yesterday for messages from yesterday including midnight boundary', () => {
		expect(formatFloatingDate(localTs(2026, 11, 9, 23, 59, 59, 999), now)).toBe(
			'Yesterday',
		);
		expect(formatFloatingDate(localTs(2026, 11, 9, 0, 0, 0, 0), now)).toBe(
			'Yesterday',
		);
		expect(
			formatFloatingDate(localTs(2026, 11, 9, 10, 0, 0), now, {
				yesterday: 'Yesterday',
			}),
		).toBe('Yesterday');
	});

	it('formats same-year dates without year', () => {
		expect(formatFloatingDate(localTs(2026, 11, 8, 23, 59, 59, 999), now)).toBe(
			'Dec 8',
		);
		expect(formatFloatingDate(localTs(2026, 0, 5, 9, 0, 0), now)).toBe('Jan 5');
	});

	it('formats prior-year dates with year', () => {
		expect(formatFloatingDate(localTs(2025, 11, 8, 12, 0, 0), now)).toBe(
			'Dec 8, 2025',
		);
		expect(formatFloatingDate(localTs(2024, 2, 15, 8, 0, 0), now)).toBe(
			'Mar 15, 2024',
		);
	});

	it('handles year and leap-year day boundaries accurately', () => {
		const jan1 = localTs(2026, 0, 1, 0, 5, 0);
		expect(formatFloatingDate(localTs(2025, 11, 31, 23, 55, 0), jan1)).toBe(
			'Yesterday',
		);
		expect(formatFloatingDate(localTs(2025, 11, 30, 12, 0, 0), jan1)).toBe(
			'Dec 30, 2025',
		);

		const mar1Leap = localTs(2024, 2, 1, 10, 0, 0);
		expect(formatFloatingDate(localTs(2024, 1, 29, 12, 0, 0), mar1Leap)).toBe(
			'Yesterday',
		);
	});

	it('returns null for invalid timestamps', () => {
		expect(formatFloatingDate(0, now)).toBeNull();
		expect(formatFloatingDate(-1000, now)).toBeNull();
		expect(formatFloatingDate(Number.NaN, now)).toBeNull();
		expect(formatFloatingDate(Number.POSITIVE_INFINITY, now)).toBeNull();
		expect(formatFloatingDate(localTs(2026, 11, 8, 12), Number.NaN)).toBeNull();
	});
});

describe('findTopVisibleMessageTs', () => {
	it('returns null for empty list or when all items are above viewport', () => {
		expect(findTopVisibleMessageTs(100, [])).toBeNull();
		expect(
			findTopVisibleMessageTs(100, [
				{ bottom: 50, ts: 1000 },
				{ bottom: 100, ts: 2000 },
			]),
		).toBeNull();
	});

	it('returns the first item whose bottom extends below containerTop', () => {
		expect(
			findTopVisibleMessageTs(100, [
				{ bottom: 40, ts: 1000 },
				{ bottom: 100, ts: 2000 },
				{ bottom: 101, ts: 3000 },
				{ bottom: 220, ts: 4000 },
			]),
		).toBe(3000);
	});
});

const componentsDir = join(__dirname, '..', 'components');
const sfcCache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const runCjs = (code: string, requireFn: (id: string) => unknown) => {
	const mod = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		mod,
		mod.exports,
		requireFn,
	);
	return mod.exports;
};

const loadComponent = (name: string): Component => {
	const hit = sfcCache.get(name);
	if (hit) return hit;
	const filename = join(componentsDir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = runCjs(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = runCjs(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	sfcCache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue')) {
		return {
			__esModule: true,
			default: loadComponent(id.replace(/^\.\//, '').replace(/\.vue$/, '')),
		};
	}
	if (id.startsWith('.')) {
		return require(join(componentsDir, id));
	}
	return require(id);
};

const makeMsg = (id: string, tsMs: number): ChatMessage => ({
	v: 1,
	id,
	room: { kind: 'manager', machine: 'mac' },
	ts_ms: tsMs,
	author: { kind: 'manager', id: 'mgr' },
	kind: 'text',
	body_md: `Message ${id}`,
	attachments: [],
});

describe('MessageList floating date pill', () => {
	beforeEach(() => {
		jest.useFakeTimers();
	});

	afterEach(() => {
		jest.useRealTimers();
		document.body.innerHTML = '';
	});

	it('shows date pill on scroll for non-today messages, hides for today, and auto-hides after idle', async () => {
		const MessageList = loadComponent('MessageList');
		const now = localTs(2026, 11, 10, 15, 0, 0);
		const props = reactive({
			messages: [
				makeMsg('prior', localTs(2025, 11, 8, 10, 0, 0)),
				makeMsg('same-year', localTs(2026, 11, 8, 10, 0, 0)),
				makeMsg('yesterday', localTs(2026, 11, 9, 10, 0, 0)),
				makeMsg('today', localTs(2026, 11, 10, 14, 0, 0)),
			],
			now,
			roomKey: 'manager',
			shownRooms: new Set<string>(['manager']),
		});

		const host = document.createElement('div');
		document.body.appendChild(host);
		const i18n = createI18n({
			legacy: false,
			locale: 'en',
			messages: { en: { manager } },
		});
		const app = createApp({ render: () => h(MessageList, props) });
		app.use(i18n);
		app.mount(host);
		await nextTick();

		const scroller = host.querySelector<HTMLElement>('.scroll')!;
		const msgEls = Array.from(host.querySelectorAll<HTMLElement>('[data-ts]'));
		expect(msgEls).toHaveLength(4);

		// Initially hidden before scroll.
		expect(host.querySelector('.floating-date-pill')).toBeNull();

		// Mock viewport geometry: scroller top at 100, each message 100px tall.
		let scrollOffset = 0;
		const setRects = () => {
			scroller.getBoundingClientRect = () =>
				({
					top: 100,
					bottom: 300,
					left: 0,
					right: 400,
					width: 400,
					height: 200,
				}) as DOMRect;
			msgEls.forEach((el, idx) => {
				const top = 100 + idx * 100 - scrollOffset;
				el.getBoundingClientRect = () =>
					({
						top,
						bottom: top + 100,
						left: 0,
						right: 400,
						width: 400,
						height: 100,
					}) as DOMRect;
			});
		};

		// Scroll to prior-year message (index 0)
		scrollOffset = 10;
		setRects();
		scroller.scrollTop = scrollOffset;
		scroller.dispatchEvent(new Event('scroll'));
		await nextTick();
		expect(host.querySelector('.floating-date-pill')?.textContent?.trim()).toBe(
			'Dec 8, 2025',
		);

		// Scroll to same-year message (index 1)
		scrollOffset = 110;
		setRects();
		scroller.scrollTop = scrollOffset;
		scroller.dispatchEvent(new Event('scroll'));
		await nextTick();
		expect(host.querySelector('.floating-date-pill')?.textContent?.trim()).toBe(
			'Dec 8',
		);

		// Scroll to yesterday message (index 2)
		scrollOffset = 210;
		setRects();
		scroller.scrollTop = scrollOffset;
		scroller.dispatchEvent(new Event('scroll'));
		await nextTick();
		expect(host.querySelector('.floating-date-pill')?.textContent?.trim()).toBe(
			'Yesterday',
		);

		// Auto-hides after idle timeout.
		jest.advanceTimersByTime(FLOATING_DATE_HIDE_MS + 10);
		await nextTick();
		expect(
			host.querySelector(
				'.floating-date-pill:not(.date-pill-fade-leave-active)',
			),
		).toBeNull();

		// Re-show on yesterday, then immediately hide when scrolling to today (index 3).
		scroller.scrollTop = 215;
		scroller.dispatchEvent(new Event('scroll'));
		await nextTick();
		expect(host.querySelector('.floating-date-pill')?.textContent?.trim()).toBe(
			'Yesterday',
		);

		scrollOffset = 310;
		setRects();
		scroller.scrollTop = scrollOffset;
		scroller.dispatchEvent(new Event('scroll'));
		await nextTick();
		expect(
			host.querySelector(
				'.floating-date-pill:not(.date-pill-fade-leave-active)',
			),
		).toBeNull();

		app.unmount();
	});
});
