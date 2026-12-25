/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { TextEncoder } from 'util';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import { createManagerStore, type ManagerApi } from '../store';
import {
	roomKey,
	type OpenQuestion,
	type RoomInfo,
	type RoomRef,
} from '../types';

if (typeof globalThis.TextEncoder === 'undefined') {
	globalThis.TextEncoder = TextEncoder as typeof globalThis.TextEncoder;
}

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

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

const loadComponent = (
	name: string,
	stubs: Record<string, Component> = {},
): Component => {
	const filename = join(__dirname, '..', 'components', `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const localRequire = (id: string): unknown => {
		if (stubs[id]) return { __esModule: true, default: stubs[id] };
		if (id === './viewHelpers') return require('../components/viewHelpers');
		return require(id);
	};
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
	return comp;
};

const mountComponent = (
	comp: Component,
	props: Record<string, unknown>,
	locale: 'en' | 'ru' = 'en',
) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: false,
		locale,
		fallbackLocale: 'en',
		messages: {
			en: { manager: enManager },
			ru: { manager: ruManager },
		},
	});
	const app = createApp({ render: () => h(comp, props) });
	app.use(i18n);
	app.mount(host);
	return {
		host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

const roomRef: RoomRef = {
	kind: 'session',
	machine: 'm_0123456789abcdef',
	session: 's_abcdefghij',
};

const q1: OpenQuestion = {
	id: 'aaaa11112222',
	text: 'Should I update the docs?',
	asked_s: 1_700_000_000,
	context: 'Only README or also API guide?',
};

const q2: OpenQuestion = {
	id: 'bbbb33334444',
	text: 'Keep the legacy flag?',
	asked_s: 1_700_000_060,
};

const makeRoom = (overrides: Partial<RoomInfo> = {}): RoomInfo => ({
	room: roomRef,
	title: 'claude',
	agent: 'claude-code',
	state: 'waiting',
	local: true,
	questions: [q1, q2],
	...overrides,
});

const makeApi = (
	roomsRef: { value: RoomInfo[] },
	overrides: Partial<ManagerApi> = {},
): ManagerApi => ({
	rooms: jest.fn(async () => roomsRef.value),
	history: jest.fn(async () => []),
	send: jest.fn(async (params) => ({
		v: 1 as const,
		id: params.id ?? 'm_1',
		room: params.room,
		author: { kind: 'owner' as const, id: 'me' },
		ts_ms: params.ts_ms ?? 1_700_000_500_000,
		kind: 'text',
		body_md: params.body_md,
	})),
	commands: jest.fn(async () => []),
	search: jest.fn(async () => []),
	queued: jest.fn(async () => []),
	cancel: jest.fn(async () => false),
	agentModels: jest.fn(async () => []),
	onMessage: jest.fn(async () => () => undefined),
	onActivity: jest.fn(async () => () => undefined),
	audit: jest.fn(async () => []),
	spawn: jest.fn(async () => undefined),
	switchAgent: jest.fn(async () => ({ new_session: { id: 's_new' } })),
	stop: jest.fn(async () => ({ exited: true })),
	remove: jest.fn(async () => undefined),
	dismissQuestion: jest.fn(async () => undefined),
	dismissAllQuestions: jest.fn(async () => 2),
	...overrides,
});

describe('QuestionsPocketPopover', () => {
	const Popover = loadComponent('QuestionsPocketPopover');

	it('renders questions and emits answer, dismiss, drop-all, and Esc close', async () => {
		const onAnswer = jest.fn();
		const onDismiss = jest.fn();
		const onDropAll = jest.fn();
		const onClose = jest.fn();
		const { host, unmount } = mountComponent(Popover, {
			questions: [q1, q2],
			local: true,
			busy: false,
			nowSeconds: 1_700_000_180,
			onAnswer,
			onDismiss,
			onDropAll,
			onClose,
		});
		try {
			expect(host.textContent).toContain('Open questions (2)');
			expect(host.textContent).toContain('Should I update the docs?');
			expect(host.textContent).toContain('Only README or also API guide?');
			expect(host.textContent).toContain('3m ago');

			const buttons = Array.from(host.querySelectorAll('button'));
			buttons.find((b) => b.textContent?.trim() === 'Answer')!.click();
			expect(onAnswer).toHaveBeenCalledWith(q1);

			buttons.find((b) => b.textContent?.trim() === 'Dismiss')!.click();
			expect(onDismiss).toHaveBeenCalledWith(q1.id);

			buttons.find((b) => b.textContent?.trim() === 'Drop all')!.click();
			expect(onDropAll).toHaveBeenCalledTimes(1);

			const dialog = host.querySelector('[role="dialog"]') as HTMLElement;
			dialog.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
			);
			await nextTick();
			expect(onClose).toHaveBeenCalledTimes(1);
		} finally {
			unmount();
		}
	});

	it('disables Dismiss and Drop all for remote rooms while keeping Answer enabled', () => {
		const { host, unmount } = mountComponent(Popover, {
			questions: [q1],
			local: false,
			busy: false,
			nowSeconds: 1_700_000_010,
		});
		try {
			expect(host.textContent).toContain('Remote session — answer only');
			const buttons = Array.from(host.querySelectorAll('button'));
			const answerBtn = buttons.find(
				(b) => b.textContent?.trim() === 'Answer',
			) as HTMLButtonElement;
			const dismissBtn = buttons.find(
				(b) => b.textContent?.trim() === 'Dismiss',
			) as HTMLButtonElement;
			const dropAllBtn = buttons.find(
				(b) => b.textContent?.trim() === 'Drop all',
			) as HTMLButtonElement;
			expect(answerBtn.disabled).toBe(false);
			expect(dismissBtn.disabled).toBe(true);
			expect(dropAllBtn.disabled).toBe(true);
		} finally {
			unmount();
		}
	});

	it('renders Russian locale labels cleanly', () => {
		const { host, unmount } = mountComponent(
			Popover,
			{
				questions: [q1],
				local: true,
				nowSeconds: 1_700_000_010,
			},
			'ru',
		);
		try {
			expect(host.textContent).toContain('Открытые вопросы (1)');
			expect(host.textContent).toContain('Ответить');
			expect(host.textContent).toContain('Скрыть');
			expect(host.textContent).toContain('Сбросить все');
		} finally {
			unmount();
		}
	});
});

describe('ChatHeader ?N badge', () => {
	const stub: Component = { render: () => h('span') };
	const Popover = loadComponent('ChatHeaderPopover', {
		'./Icon.vue': stub,
	});
	const Header = loadComponent('ChatHeader', {
		'./Avatar.vue': stub,
		'./Icon.vue': stub,
		'./StatePill.vue': stub,
		'./ChatHeaderPopover.vue': Popover,
		'./AgentConfigPopover.vue': stub,
		'./VoiceBriefingButton.vue': stub,
	});

	it('shows attention count on more button and ?N trigger inside popover, hides when empty, and emits toggle-questions', async () => {
		const onToggleQuestions = jest.fn();
		const { host, unmount } = mountComponent(Header, {
			info: makeRoom(),
			questionsOpen: true,
			onToggleQuestions,
		});
		try {
			const badge = host.querySelector('[data-attention-badge]');
			expect(badge?.textContent?.trim()).toBe('2');
			(
				host.querySelector('[data-act="more-actions"]') as HTMLButtonElement
			).click();
			await nextTick();
			const trigger = host.querySelector(
				'.qpocket-trigger',
			) as HTMLButtonElement;
			expect(trigger).not.toBeNull();
			expect(trigger.textContent).toContain('?2');
			trigger.click();
			expect(onToggleQuestions).toHaveBeenCalledTimes(1);
		} finally {
			unmount();
		}

		const empty = mountComponent(Header, {
			info: makeRoom({ questions: [] }),
		});
		try {
			expect(empty.host.querySelector('[data-attention-badge]')).toBeNull();
			(
				empty.host.querySelector(
					'[data-act="more-actions"]',
				) as HTMLButtonElement
			).click();
			await nextTick();
			expect(empty.host.querySelector('.qpocket-trigger')).toBeNull();
		} finally {
			empty.unmount();
		}
	});
});

describe('Manager store questions pocket actions', () => {
	it('tracks multiple answered questions and auto-dismisses only those still quoted on send', async () => {
		const roomsRef = { value: [makeRoom()] };
		const dismissQuestion = jest.fn(async () => undefined);
		const api = makeApi(roomsRef, { dismissQuestion });
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(roomRef));

		store.answerQuestion(roomRef, q1);
		store.answerQuestion(roomRef, q2);
		expect(store.draft.text).toContain(`> ${q1.text}`);
		expect(store.draft.text).toContain(`> ${q2.text}`);

		// User edits away q1's quote and only replies to q2.
		await store.onInput(`> ${q2.text}\n\nYes, keep it.`);
		await store.send();
		await Promise.resolve();

		expect(dismissQuestion).toHaveBeenCalledTimes(1);
		expect(dismissQuestion).toHaveBeenCalledWith(roomRef, q2.id);
	});

	it('dismisses single and all questions for local rooms and refuses remote rooms', async () => {
		const roomsRef = { value: [makeRoom()] };
		const dismissQuestion = jest.fn(async () => undefined);
		const dismissAllQuestions = jest.fn(async () => 1);
		const api = makeApi(roomsRef, { dismissQuestion, dismissAllQuestions });
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(roomRef));

		await store.dismissQuestion(roomRef, q1.id);
		expect(dismissQuestion).toHaveBeenCalledWith(roomRef, q1.id);

		await store.dismissAllQuestions(roomRef);
		expect(dismissAllQuestions).toHaveBeenCalledWith(roomRef);

		// Remote room without capability is refused; with can_dismiss_questions it succeeds.
		roomsRef.value = [makeRoom({ local: false })];
		await store.loadRooms();
		dismissQuestion.mockClear();
		dismissAllQuestions.mockClear();
		await store.dismissQuestion(roomRef, q1.id);
		await store.dismissAllQuestions(roomRef);
		expect(dismissQuestion).not.toHaveBeenCalled();
		expect(dismissAllQuestions).not.toHaveBeenCalled();

		roomsRef.value = [makeRoom({ local: false, can_dismiss_questions: true })];
		await store.loadRooms();
		await store.dismissQuestion(roomRef, q1.id);
		expect(dismissQuestion).toHaveBeenCalledWith(roomRef, q1.id);
		await store.dismissAllQuestions(roomRef);
		expect(dismissAllQuestions).toHaveBeenCalledWith(roomRef);
	});

	it('prunes pending answer questions when resync removes them (e.g. consent revocation)', async () => {
		const roomsRef = { value: [makeRoom()] };
		const dismissQuestion = jest.fn(async () => undefined);
		const api = makeApi(roomsRef, { dismissQuestion });
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(roomRef));

		store.answerQuestion(roomRef, q1);
		expect(store.pendingAnswerQuestionsByRoom[roomKey(roomRef)]?.length).toBe(
			1,
		);

		roomsRef.value = [makeRoom({ questions: [] })];
		await store.loadRooms();
		expect(
			store.pendingAnswerQuestionsByRoom[roomKey(roomRef)],
		).toBeUndefined();
	});
});
