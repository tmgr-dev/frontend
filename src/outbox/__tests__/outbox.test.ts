import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';
import { copyAndOpenOutboxDraft } from '../api';
import {
	compressContextMessages,
	computeSnoozeUntil,
	isEditableElement,
	isSafeDeepLink,
	nextSelectedId,
	stepSelectedId,
} from '../logic';
import type { OutboxContextMessage, OutboxItem } from '../types';

const mockInvoke = jest.fn();
const mockListen = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@tauri-apps/api/event', () => ({
	listen: (...args: unknown[]) => mockListen(...args),
}));

jest.mock('@tauri-apps/api/window', () => ({
	getCurrentWindow: () => ({
		onCloseRequested: jest.fn().mockResolvedValue(jest.fn()),
		destroy: jest.fn().mockResolvedValue(undefined),
	}),
}));

jest.mock('@/components/desktop/DockBackButton.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));

const makeMessages = (count: number, targetIdx = 0): OutboxContextMessage[] =>
	Array.from({ length: count }, (_, i) => ({
		author: `User ${i + 1}`,
		time: `09:${String(i).padStart(2, '0')}`,
		text: `Message ${i + 1}`,
		isTarget: i === targetIdx ? true : undefined,
	}));

const makeItem = (overrides: Partial<OutboxItem> = {}): OutboxItem => ({
	id: 'ob_000000000001aabbccddeeff0011',
	channel: 'telegram',
	who: 'Alex (Product)',
	where: 'Direct message',
	deepLink: 'tg://resolve?domain=alex_pm',
	urgency: 'urgent',
	promiseLabel: 'Client waiting',
	lastTopic: {
		topic: 'CSV export fix in 0.9.220',
		status: 'Released 20 min ago',
		waitingFor: 'Confirm to Alex',
	},
	replyTarget: {
		author: 'Alex',
		time: '09:38',
		text: 'Did it ship today?',
	},
	contextMessages: makeMessages(3, 0),
	variants: [
		{ label: '1 · Direct', text: 'Yes, shipped in 0.9.220.' },
		{ label: '2 · Short', text: 'Shipped in 0.9.220.' },
	],
	activeVariantIndex: 0,
	draftText: 'Yes, shipped in 0.9.220.',
	state: 'pending',
	createdAt: 1000,
	updatedAt: 2000,
	...overrides,
});

const loadOutboxApp = () => {
	const filename = join(__dirname, '../components/App.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'outbox-app' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'outbox-app',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpile = (code: string) =>
		ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			require,
			module,
			module.exports,
		);
		return module.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

beforeEach(async () => {
	mockInvoke.mockReset();
	mockListen.mockReset();
	mockListen.mockResolvedValue(jest.fn());
	await setLocale('en', { persist: false });
});

describe('outbox logic', () => {
	it('compresses context messages only when > 10 and not expanded', () => {
		const ten = makeMessages(10, 2);
		expect(compressContextMessages(ten, false).mode).toBe('all');
		expect(compressContextMessages(ten, false).head).toHaveLength(10);

		const twentyTwo = makeMessages(22, 0);
		const comp = compressContextMessages(twentyTwo, false);
		expect(comp.mode).toBe('compressed');
		expect(comp.head).toHaveLength(5);
		expect(comp.middle).toHaveLength(12);
		expect(comp.tail).toHaveLength(5);
		expect(comp.head[0].text).toBe('Message 1');
		expect(comp.tail[4].text).toBe('Message 22');

		const expanded = compressContextMessages(twentyTwo, true);
		expect(expanded.mode).toBe('all');
		expect(expanded.head).toHaveLength(22);

		const targetLast = makeMessages(22, 21);
		const compLast = compressContextMessages(targetLast, false);
		expect(compLast.head).toHaveLength(5);
		expect(compLast.middle).toHaveLength(12);
		expect(compLast.tail).toHaveLength(5);
		expect(compLast.tail[4].isTarget).toBe(true);
	});

	it('validates allowed deep link schemes and blocks dangerous ones', () => {
		expect(
			isSafeDeepLink('https://gitlab.com/org/repo/-/merge_requests/1'),
		).toBe(true);
		expect(isSafeDeepLink('http://localhost:3000/channel/backend')).toBe(true);
		expect(isSafeDeepLink('tg://resolve?domain=alex_pm')).toBe(true);
		expect(isSafeDeepLink('slack://channel?team=T1&id=C1')).toBe(true);
		expect(isSafeDeepLink('mailto:alex@example.com')).toBe(true);

		expect(isSafeDeepLink('javascript:alert(1)')).toBe(false);
		expect(isSafeDeepLink('file:///etc/passwd')).toBe(false);
		expect(isSafeDeepLink('data:text/html,<script>')).toBe(false);
		expect(isSafeDeepLink('')).toBe(false);
		expect(isSafeDeepLink(undefined)).toBe(false);
	});

	it('computes snooze presets and steps selection cleanly', () => {
		const base = new Date('2026-12-02T08:30:00Z').getTime();
		expect(computeSnoozeUntil('2h', base)).toBe(base + 2 * 3_600_000);
		const tom = new Date(computeSnoozeUntil('tomorrow10', base));
		expect(tom.getHours()).toBe(10);
		expect(tom.getMinutes()).toBe(0);

		const items = [
			makeItem({ id: 'ob_1', state: 'pending' }),
			makeItem({ id: 'ob_2', state: 'pending' }),
			makeItem({ id: 'ob_3', state: 'done' }),
		];
		expect(nextSelectedId(items, 'pending', null)).toBe('ob_1');
		expect(stepSelectedId(items, 'pending', 'ob_1', 1)).toBe('ob_2');
		expect(stepSelectedId(items, 'pending', 'ob_2', 1)).toBe('ob_1');
		expect(stepSelectedId(items, 'pending', 'ob_1', -1)).toBe('ob_2');
	});

	it('detects editable targets for hotkey guarding', () => {
		expect(
			isEditableElement({ tagName: 'TEXTAREA' } as unknown as EventTarget),
		).toBe(true);
		expect(
			isEditableElement({ tagName: 'INPUT' } as unknown as EventTarget),
		).toBe(true);
		expect(
			isEditableElement({
				tagName: 'DIV',
				isContentEditable: true,
			} as unknown as EventTarget),
		).toBe(true);
		expect(
			isEditableElement({ tagName: 'BUTTON' } as unknown as EventTarget),
		).toBe(false);
	});
});

describe('outbox api copyAndOpenOutboxDraft', () => {
	it('copies draft and invokes outbox_open_link for safe links', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		Object.defineProperty(globalThis, 'navigator', {
			value: { clipboard: { writeText } },
			configurable: true,
		});
		mockInvoke.mockResolvedValue(undefined);

		const res = await copyAndOpenOutboxDraft(
			'Hello Alex',
			'tg://resolve?domain=alex_pm',
		);
		expect(writeText).toHaveBeenCalledWith('Hello Alex');
		expect(mockInvoke).toHaveBeenCalledWith('outbox_open_link', {
			url: 'tg://resolve?domain=alex_pm',
		});
		expect(res).toEqual({ copied: true, opened: true, unsafeLink: false });
	});

	it('blocks unsafe links without invoking outbox_open_link', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		Object.defineProperty(globalThis, 'navigator', {
			value: { clipboard: { writeText } },
			configurable: true,
		});

		const res = await copyAndOpenOutboxDraft(
			'Hello',
			'javascript:alert(document.cookie)',
		);
		expect(mockInvoke).not.toHaveBeenCalled();
		expect(res).toEqual({ copied: true, opened: false, unsafeLink: true });
	});

	it('aborts before opening deep link when clipboard copy fails', async () => {
		const writeText = jest.fn().mockRejectedValue(new Error('denied'));
		Object.defineProperty(globalThis, 'navigator', {
			value: { clipboard: { writeText } },
			configurable: true,
		});

		const res = await copyAndOpenOutboxDraft(
			'Hello',
			'tg://resolve?domain=alex_pm',
		);
		expect(mockInvoke).not.toHaveBeenCalled();
		expect(res).toEqual({ copied: false, opened: false, unsafeLink: false });
	});
});

describe('Outbox App.vue', () => {
	it('renders lastTopic, replyTarget, variants, and compressed >10 context drawer', async () => {
		const App = loadOutboxApp();
		const longItem = makeItem({
			contextMessages: makeMessages(16, 0),
			contextSummary: '6 messages summarized',
		});
		const html = await renderToString(
			createSSRApp({
				...App,
				data() {
					return {
						...App.data.call(this),
						items: [longItem],
						selectedId: longItem.id,
						expandedContexts: new Set([longItem.id]),
					};
				},
			}).use(i18n),
		);

		expect(html).toContain('data-testid="outbox-last-topic"');
		expect(html).toContain('CSV export fix in 0.9.220');
		expect(html).toContain('data-testid="outbox-reply-target"');
		expect(html).toContain('Did it ship today?');
		expect(html).toContain('data-testid="outbox-variant-0"');
		expect(html).toContain('data-testid="outbox-variant-1"');
		expect(html).toContain('data-testid="outbox-context-summary"');
		expect(html).toContain('6 messages summarized');
		expect(html).toContain('Copy &amp; open in Telegram');
	});
});
