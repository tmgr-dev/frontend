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
	canShowLocalPty,
	canShowPty,
	isMacPlatform,
	isPtyToggleShortcut,
	isTransientPtyCloseReason,
	ptyShortcutLabel,
} from '../ptyView';
import type { RoomInfo } from '../types';

const mockAttach = jest.fn();
const mockAck = jest.fn();
const mockInput = jest.fn();
const mockResize = jest.fn();
const mockScroll = jest.fn();
const mockDetach = jest.fn();
const mockOpenExternalUrl = jest.fn();

const mockTermOpen = jest.fn();
const mockTermFocus = jest.fn();
const mockTermWrite = jest.fn((_data: string, done?: () => void) => done?.());
const mockTermReset = jest.fn();
const mockTermDispose = jest.fn();
const mockFit = jest.fn();
const mockResizeDispose = jest.fn();
let resizeCallback: ((size: { cols: number; rows: number }) => void) | null =
	null;
let wiredController: {
	handleKey: (e: unknown) => boolean;
	wheel: (d: number) => void;
	onInput: (d: string) => void;
	onBinary: (d: string) => void;
	mouseTracking: () => boolean;
} | null = null;
let linkHandler: ((uri: string) => void) | null = null;

const mockTerm = {
	cols: 80,
	rows: 24,
	modes: { mouseTrackingMode: 'none' },
	open: mockTermOpen,
	focus: mockTermFocus,
	write: mockTermWrite,
	reset: mockTermReset,
	dispose: mockTermDispose,
	onResize: jest.fn((cb: (size: { cols: number; rows: number }) => void) => {
		resizeCallback = cb;
		return { dispose: mockResizeDispose };
	}),
};

const mockCreateXterm = jest.fn((onLink: (uri: string) => void) => {
	linkHandler = onLink;
	return {
		term: mockTerm,
		fit: { fit: mockFit },
		dispose: mockTermDispose,
	};
});

const mockWireTerminal = jest.fn(
	(
		_term: unknown,
		_host: HTMLElement,
		controller: NonNullable<typeof wiredController>,
	) => {
		wiredController = controller;
	},
);

jest.mock('@tauri-apps/api/core', () => ({
	invoke: jest.fn(),
	Channel: jest.fn().mockImplementation(() => ({ onmessage: null })),
}));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../api', () => ({
	managerPtyAttach: (...args: unknown[]) => mockAttach(...args),
	managerPtyAck: (...args: unknown[]) => mockAck(...args),
	managerPtyInput: (...args: unknown[]) => mockInput(...args),
	managerPtyResize: (...args: unknown[]) => mockResize(...args),
	managerPtyScroll: (...args: unknown[]) => mockScroll(...args),
	managerPtyDetach: (...args: unknown[]) => mockDetach(...args),
	managerOpenExternalUrl: (...args: unknown[]) => mockOpenExternalUrl(...args),
}));
jest.mock('@/runner-terminal/xterm', () => ({
	createXterm: (onLink: (uri: string) => void) => mockCreateXterm(onLink),
	wireTerminal: (
		term: unknown,
		host: HTMLElement,
		controller: NonNullable<typeof wiredController>,
	) => mockWireTerminal(term, host, controller),
}));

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
	if (id === '../types') return require('../types');
	if (id === '../format') return require('../format');
	if (id === '../sessionTitle') return require('../sessionTitle');
	if (id === '../ptyView') return require('../ptyView');
	if (id === '../api') return require('../api');
	if (id === '@/runner-terminal/controller')
		return require('../../runner-terminal/controller');
	if (id === '@/runner-terminal/xterm')
		return require('@/runner-terminal/xterm');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const makeInfo = (overrides: Partial<RoomInfo> = {}): RoomInfo => ({
	room: { kind: 'session', machine: 'mac-1', session: 's_1234567890' },
	title: 'Claude',
	state: 'working',
	local: true,
	...overrides,
});

describe('ptyView helpers', () => {
	test('canShowLocalPty allows only active local session rooms', () => {
		expect(canShowLocalPty(makeInfo())).toBe(true);
		expect(canShowLocalPty(makeInfo({ state: 'waiting' }))).toBe(true);
		expect(canShowLocalPty(makeInfo({ state: 'exited' }))).toBe(false);
		expect(canShowLocalPty(makeInfo({ local: false }))).toBe(false);
		expect(canShowLocalPty(makeInfo({ local: undefined }))).toBe(false);
		expect(
			canShowLocalPty(
				makeInfo({
					room: { kind: 'manager', machine: 'mac-1' },
					manager_running: true,
					state: 'working',
				}),
			),
		).toBe(true);
		expect(
			canShowLocalPty(
				makeInfo({
					room: { kind: 'manager', machine: 'mac-1' },
					manager_running: true,
					state: 'blocked',
				}),
			),
		).toBe(true);
		expect(
			canShowLocalPty(
				makeInfo({
					room: { kind: 'manager', machine: 'mac-1' },
					manager_running: false,
				}),
			),
		).toBe(false);
		expect(
			canShowLocalPty(
				makeInfo({
					room: { kind: 'manager', machine: 'mac-1' },
					manager_running: true,
					state: 'exited',
				}),
			),
		).toBe(false);
		expect(
			canShowLocalPty(
				makeInfo({ room: { kind: 'manager', machine: 'mac-1' } }),
			),
		).toBe(false);
		expect(
			canShowLocalPty(
				makeInfo({ room: { kind: 'session', machine: 'mac-1', session: '' } }),
			),
		).toBe(false);
		expect(canShowLocalPty(undefined)).toBe(false);
	});

	test('canShowPty allows active local sessions and remote sessions with can_pty', () => {
		expect(canShowPty(makeInfo())).toBe(true);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: true,
					room: { kind: 'session', machine: 'mx_remote', session: 's_remote' },
				}),
			),
		).toBe(true);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: false,
					room: { kind: 'session', machine: 'mx_remote', session: 's_remote' },
				}),
			),
		).toBe(false);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: undefined,
					room: { kind: 'session', machine: 'mx_remote', session: 's_remote' },
				}),
			),
		).toBe(false);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: true,
					state: 'exited',
					room: { kind: 'session', machine: 'mx_remote', session: 's_remote' },
				}),
			),
		).toBe(false);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: true,
					manager_running: true,
					state: 'blocked',
					room: { kind: 'manager', machine: 'mx_remote' },
				}),
			),
		).toBe(true);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: false,
					manager_running: true,
					room: { kind: 'manager', machine: 'mx_remote' },
				}),
			),
		).toBe(false);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: true,
					manager_running: false,
					room: { kind: 'manager', machine: 'mx_remote' },
				}),
			),
		).toBe(false);
		expect(
			canShowPty(
				makeInfo({
					local: false,
					can_pty: true,
					room: { kind: 'manager', machine: 'mx_remote' },
				}),
			),
		).toBe(false);
	});

	test('isPtyToggleShortcut matches Cmd+Shift+T on Mac and Ctrl+Alt+Shift+T elsewhere', () => {
		expect(
			isPtyToggleShortcut({ key: 'T', metaKey: true, shiftKey: true }, true),
		).toBe(true);
		expect(
			isPtyToggleShortcut(
				{ key: 't', code: 'KeyT', metaKey: true, shiftKey: true },
				true,
			),
		).toBe(true);
		expect(
			isPtyToggleShortcut({ key: 'T', ctrlKey: true, shiftKey: true }, true),
		).toBe(false);
		expect(
			isPtyToggleShortcut({ key: 'T', metaKey: true, shiftKey: false }, true),
		).toBe(false);
		expect(
			isPtyToggleShortcut(
				{ key: 'T', metaKey: true, altKey: true, shiftKey: true },
				true,
			),
		).toBe(false);

		expect(
			isPtyToggleShortcut(
				{ key: 'T', ctrlKey: true, altKey: true, shiftKey: true },
				false,
			),
		).toBe(true);
		expect(
			isPtyToggleShortcut({ key: 'T', metaKey: true, shiftKey: true }, false),
		).toBe(false);
		expect(
			isPtyToggleShortcut({ key: 'T', ctrlKey: true, shiftKey: true }, false),
		).toBe(false);
	});

	test('ptyShortcutLabel formats platform shortcut', () => {
		expect(ptyShortcutLabel('macos')).toBe('Cmd+Shift+T');
		expect(ptyShortcutLabel('linux')).toBe('Ctrl+Alt+Shift+T');
		expect(ptyShortcutLabel('windows')).toBe('Ctrl+Alt+Shift+T');
	});
});

describe('ChatHeader Chat | PTY segmented toggle', () => {
	test('renders toggle only when canPty is true and emits update:view-mode', async () => {
		const host = document.createElement('div');
		document.body.appendChild(host);
		const modes: string[] = [];
		const state = reactive({
			info: makeInfo(),
			canPty: true,
			viewMode: 'chat' as 'chat' | 'pty',
		});
		const app = createApp({
			render: () =>
				h(load('ChatHeader'), {
					info: state.info,
					canPty: state.canPty,
					viewMode: state.viewMode,
					ptyShortcut: 'Cmd+Shift+T',
					'onUpdate:view-mode': (mode: 'chat' | 'pty') => {
						modes.push(mode);
						state.viewMode = mode;
					},
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();

		const chatBtn = host.querySelector<HTMLButtonElement>(
			'[data-view-mode="chat"]',
		);
		const ptyBtn = host.querySelector<HTMLButtonElement>(
			'[data-view-mode="pty"]',
		);
		expect(chatBtn).not.toBeNull();
		expect(ptyBtn).not.toBeNull();
		expect(chatBtn?.getAttribute('aria-pressed')).toBe('true');
		expect(ptyBtn?.getAttribute('aria-pressed')).toBe('false');

		ptyBtn!.click();
		await nextTick();
		expect(modes).toEqual(['pty']);
		expect(ptyBtn?.getAttribute('aria-pressed')).toBe('true');
		expect(chatBtn?.getAttribute('aria-pressed')).toBe('false');

		state.canPty = false;
		await nextTick();
		expect(host.querySelector('[data-view-mode="pty"]')).toBeNull();

		app.unmount();
		host.remove();
	});

	test('renders Start Manager when local manager is stopped and Restart Manager when blocked', async () => {
		const host = document.createElement('div');
		document.body.appendChild(host);
		const events: string[] = [];
		const state = reactive({
			info: makeInfo({
				room: { kind: 'manager', machine: 'mac-1' },
				title: 'Manager',
				local: true,
				manager_running: false,
				state: undefined,
			}),
		});
		const app = createApp({
			render: () =>
				h(load('ChatHeader'), {
					info: state.info,
					canPty: false,
					viewMode: 'chat',
					'onStart-manager': () => events.push('start'),
					'onRestart-manager': () => events.push('restart'),
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();

		host.querySelector<HTMLButtonElement>('[data-act="more-actions"]')!.click();
		await nextTick();
		const startBtn = host.querySelector<HTMLButtonElement>(
			'[data-act="start-manager"]',
		);
		expect(startBtn).not.toBeNull();
		expect(host.querySelector('[data-act="restart-manager"]')).toBeNull();
		startBtn!.click();
		expect(events).toEqual(['start']);

		state.info = makeInfo({
			room: { kind: 'manager', machine: 'mac-1' },
			title: 'Manager',
			local: true,
			manager_running: true,
			state: 'blocked',
		});
		await nextTick();
		host.querySelector<HTMLButtonElement>('[data-act="more-actions"]')!.click();
		await nextTick();
		expect(host.querySelector('[data-act="start-manager"]')).toBeNull();
		const restartBtn = host.querySelector<HTMLButtonElement>(
			'[data-act="restart-manager"]',
		);
		expect(restartBtn).not.toBeNull();
		restartBtn!.click();
		expect(events).toEqual(['start', 'restart']);

		app.unmount();
		host.remove();
	});
});

describe('ManagerPtyView lifecycle hygiene', () => {
	let disconnectSpy: jest.Mock;
	let observeSpy: jest.Mock;
	const origResizeObserver = globalThis.ResizeObserver;

	beforeEach(() => {
		jest.clearAllMocks();
		resizeCallback = null;
		wiredController = null;
		linkHandler = null;
		mockTerm.cols = 80;
		mockTerm.rows = 24;
		mockAck.mockResolvedValue(undefined);
		mockInput.mockResolvedValue(undefined);
		mockResize.mockResolvedValue(undefined);
		mockScroll.mockResolvedValue(undefined);
		mockDetach.mockResolvedValue(undefined);
		mockOpenExternalUrl.mockResolvedValue(undefined);
		disconnectSpy = jest.fn();
		observeSpy = jest.fn();
		globalThis.ResizeObserver = jest.fn().mockImplementation(() => ({
			observe: observeSpy,
			disconnect: disconnectSpy,
		})) as unknown as typeof ResizeObserver;
	});

	afterEach(() => {
		globalThis.ResizeObserver = origResizeObserver;
	});

	test('attaches, streams frames, handles resize/links, and detaches cleanly on unmount', async () => {
		let frameCb: ((frame: unknown) => void) | null = null;
		mockAttach.mockImplementation(
			async (
				_sid: string,
				cb: (frame: unknown) => void,
				_cols: number,
				_rows: number,
			) => {
				frameCb = cb;
				return {
					attachId: 101,
					session: 's_1234567890',
					name: 'Claude',
					task: null,
					state: { kind: 'working', sinceMs: 1, detail: null },
				};
			},
		);

		const host = document.createElement('div');
		document.body.appendChild(host);
		const onBack = jest.fn();
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: 's_1234567890',
					shortcut: 'Cmd+Shift+T',
					onBack,
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();
		await Promise.resolve();

		expect(host.textContent).toContain(
			'Live terminal · Cmd+Shift+T back to Chat',
		);
		expect(mockAttach).toHaveBeenCalledWith(
			's_1234567890',
			expect.any(Function),
			80,
			24,
		);
		expect(observeSpy).toHaveBeenCalledTimes(1);

		frameCb!({ type: 'data', seq: 42, data: 'hello\r\n' });
		expect(mockTermWrite).toHaveBeenCalledWith(
			'hello\r\n',
			expect.any(Function),
		);
		expect(mockAck).toHaveBeenCalledWith(101, 42);

		resizeCallback!({ cols: 100, rows: 30 });
		expect(mockResize).toHaveBeenCalledWith(101, 100, 30);

		linkHandler!('https://example.com');
		expect(mockOpenExternalUrl).toHaveBeenCalledWith('https://example.com');

		app.unmount();
		expect(mockDetach).toHaveBeenCalledWith(101);
		expect(disconnectSpy).toHaveBeenCalledTimes(1);
		expect(mockResizeDispose).toHaveBeenCalledTimes(1);
		expect(mockTermDispose).toHaveBeenCalledTimes(1);
		host.remove();
	});

	test('detaches by attachId if unmounted while attach is still in-flight and suppresses pre-attach input', async () => {
		let resolveAttach!: (v: unknown) => void;
		mockAttach.mockImplementation(
			() =>
				new Promise((resolve) => {
					resolveAttach = resolve;
				}),
		);

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: 's_inflight01',
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();

		wiredController!.onInput('typed-too-early');
		expect(mockInput).not.toHaveBeenCalled();

		app.unmount();
		expect(mockDetach).not.toHaveBeenCalled();

		resolveAttach({
			attachId: 202,
			session: 's_inflight01',
			name: 'Claude',
			task: null,
			state: { kind: 'working', sinceMs: 1, detail: null },
		});
		await Promise.resolve();
		await Promise.resolve();

		expect(mockDetach).toHaveBeenCalledWith(202);
		host.remove();
	});

	test('detaches old attachId on sessionId change and drops delayed ACKs from previous session', async () => {
		let deferredWriteDone: (() => void) | null = null;
		mockTermWrite.mockImplementationOnce((_data: string, done?: () => void) => {
			deferredWriteDone = done ?? null;
		});
		let cbOne: ((frame: unknown) => void) | null = null;
		mockAttach
			.mockImplementationOnce(
				async (_sid: string, cb: (frame: unknown) => void) => {
					cbOne = cb;
					return {
						attachId: 301,
						session: 's_one0000001',
						name: 'One',
						task: null,
						state: { kind: 'working', sinceMs: 1, detail: null },
					};
				},
			)
			.mockResolvedValueOnce({
				attachId: 302,
				session: 's_two0000002',
				name: 'Two',
				task: null,
				state: { kind: 'working', sinceMs: 1, detail: null },
			});

		const host = document.createElement('div');
		document.body.appendChild(host);
		const state = reactive({ sessionId: 's_one0000001' });
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: state.sessionId,
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();
		await Promise.resolve();

		cbOne!({ type: 'data', seq: 77, data: 'from-one' });
		expect(deferredWriteDone).not.toBeNull();

		state.sessionId = 's_two0000002';
		await nextTick();
		await Promise.resolve();

		expect(mockDetach).toHaveBeenCalledWith(301);
		expect(mockTermReset).toHaveBeenCalled();
		expect(mockAttach).toHaveBeenCalledWith(
			's_two0000002',
			expect.any(Function),
			80,
			24,
		);

		deferredWriteDone!();
		expect(mockAck).not.toHaveBeenCalled();

		app.unmount();
		expect(mockDetach).toHaveBeenCalledWith(302);
		host.remove();
	});

	test('replays frames delivered before attach promise resolves', async () => {
		let resolveAttach!: (v: unknown) => void;
		let frameCb: ((frame: unknown) => void) | null = null;
		mockAttach.mockImplementation(
			(_sid: string, cb: (frame: unknown) => void) => {
				frameCb = cb;
				return new Promise((resolve) => {
					resolveAttach = resolve;
				});
			},
		);

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: 's_buffered01',
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();

		frameCb!({ type: 'data', seq: 9, data: 'early-frame' });
		expect(mockTermWrite).not.toHaveBeenCalled();

		resolveAttach({
			attachId: 404,
			session: 's_buffered01',
			name: 'Claude',
			task: null,
			state: { kind: 'working', sinceMs: 1, detail: null },
		});
		await Promise.resolve();
		await Promise.resolve();

		expect(mockTermWrite).toHaveBeenCalledWith(
			'early-frame',
			expect.any(Function),
		);
		expect(mockAck).toHaveBeenCalledWith(404, 9);

		app.unmount();
		host.remove();
	});

	test('blocks toggle shortcut from leaking into xterm stdin', async () => {
		mockAttach.mockResolvedValue({
			attachId: 505,
			session: 's_1234567890',
			name: 'Claude',
			task: null,
			state: { kind: 'working', sinceMs: 1, detail: null },
		});

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: 's_1234567890',
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();

		const mac = isMacPlatform();
		expect(
			wiredController!.handleKey(
				mac
					? {
							key: 'T',
							code: 'KeyT',
							metaKey: true,
							shiftKey: true,
					  }
					: {
							key: 'T',
							code: 'KeyT',
							ctrlKey: true,
							altKey: true,
							shiftKey: true,
					  },
			),
		).toBe(true);

		app.unmount();
		host.remove();
	});

	test('passes remote machine to managerPtyAttach and detaches when machine changes', async () => {
		mockAttach
			.mockResolvedValueOnce({
				attachId: 101,
				session: 's_remote_1',
				name: 'TMGR-AGY',
				task: null,
				state: { kind: 'working', sinceMs: 1, detail: null },
			})
			.mockResolvedValueOnce({
				attachId: 102,
				session: 's_remote_1',
				name: 'TMGR-AGY',
				task: null,
				state: { kind: 'working', sinceMs: 2, detail: null },
			});

		const state = reactive({ machine: 'mx_remote_a', sessionId: 's_remote_1' });
		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: state.sessionId,
					machine: state.machine,
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();
		await Promise.resolve();

		expect(mockAttach).toHaveBeenCalledTimes(1);
		expect(mockAttach.mock.calls[0][0]).toBe('s_remote_1');
		expect(mockAttach.mock.calls[0][4]).toBe('mx_remote_a');

		state.machine = 'mx_remote_b';
		await nextTick();
		await Promise.resolve();

		expect(mockDetach).toHaveBeenCalledWith(101);
		expect(mockAttach).toHaveBeenCalledTimes(2);
		expect(mockAttach.mock.calls[1][4]).toBe('mx_remote_b');

		app.unmount();
		expect(mockDetach).toHaveBeenCalledWith(102);
		host.remove();
	});

	test('attaches manager room PTY with empty sessionId for local and remote machines', async () => {
		mockAttach
			.mockResolvedValueOnce({
				attachId: 601,
				session: 's_mgr_local',
				name: 'manager',
				task: null,
				state: { kind: 'blocked', sinceMs: 1, detail: null },
			})
			.mockResolvedValueOnce({
				attachId: 602,
				session: 's_mgr_remote',
				name: 'manager',
				task: null,
				state: { kind: 'working', sinceMs: 2, detail: null },
			});

		const state = reactive({ machine: '', roomKind: 'manager' as const });
		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			render: () =>
				h(load('ManagerPtyView'), {
					sessionId: '',
					roomKind: state.roomKind,
					machine: state.machine,
					shortcut: 'Cmd+Shift+T',
				}),
		}).use(i18n);
		app.mount(host);
		await nextTick();
		await Promise.resolve();

		expect(mockAttach).toHaveBeenCalledTimes(1);
		expect(mockAttach.mock.calls[0][0]).toBe('');
		expect(mockAttach.mock.calls[0][4]).toBeUndefined();
		expect(mockAttach.mock.calls[0][5]).toBe('manager');

		state.machine = 'mx_remote_mgr';
		await nextTick();
		await Promise.resolve();

		expect(mockDetach).toHaveBeenCalledWith(601);
		expect(mockAttach).toHaveBeenCalledTimes(2);
		expect(mockAttach.mock.calls[1][0]).toBe('');
		expect(mockAttach.mock.calls[1][4]).toBe('mx_remote_mgr');
		expect(mockAttach.mock.calls[1][5]).toBe('manager');

		app.unmount();
		expect(mockDetach).toHaveBeenCalledWith(602);
		host.remove();
	});

	test('batches remote PTY acks every 150ms instead of sending one per frame', async () => {
		jest.useFakeTimers();
		try {
			let frameCb: ((frame: unknown) => void) | null = null;
			mockAttach.mockImplementation(
				(_sid: string, cb: (f: unknown) => void) => {
					frameCb = cb;
					return Promise.resolve({
						attachId: 701,
						session: 's_remote_ack',
						name: 'Claude',
						task: null,
						state: { kind: 'working', sinceMs: 1, detail: null },
					});
				},
			);

			const host = document.createElement('div');
			document.body.appendChild(host);
			const app = createApp({
				render: () =>
					h(load('ManagerPtyView'), {
						sessionId: 's_remote_ack',
						machine: 'mx_remote_a',
						shortcut: 'Cmd+Shift+T',
					}),
			}).use(i18n);
			app.mount(host);
			await nextTick();
			await Promise.resolve();

			frameCb!({ type: 'data', seq: 1, data: 'a' });
			expect(mockAck).toHaveBeenCalledTimes(1);
			expect(mockAck).toHaveBeenLastCalledWith(701, 1);

			frameCb!({ type: 'data', seq: 2, data: 'b' });
			frameCb!({ type: 'data', seq: 3, data: 'c' });
			frameCb!({ type: 'data', seq: 4, data: 'd' });
			expect(mockAck).toHaveBeenCalledTimes(1);

			jest.advanceTimersByTime(150);
			expect(mockAck).toHaveBeenCalledTimes(2);
			expect(mockAck).toHaveBeenLastCalledWith(701, 4);

			app.unmount();
			host.remove();
		} finally {
			jest.useRealTimers();
		}
	});

	test('quietly auto-reattaches on transient idle timeout without showing closed overlay', async () => {
		jest.useFakeTimers();
		try {
			expect(isTransientPtyCloseReason('idle timeout')).toBe(true);
			expect(isTransientPtyCloseReason('session exited')).toBe(false);
			expect(isTransientPtyCloseReason('connection forbidden')).toBe(false);
			expect(isTransientPtyCloseReason('session exited on timeout')).toBe(
				false,
			);
			expect(isTransientPtyCloseReason('replaced by another connection')).toBe(
				false,
			);

			let frameCb: ((frame: unknown) => void) | null = null;
			let nextAttachId = 801;
			mockAttach.mockImplementation(
				(_sid: string, cb: (f: unknown) => void) => {
					frameCb = cb;
					const attachId = nextAttachId++;
					return Promise.resolve({
						attachId,
						session: 's_remote_idle',
						name: 'Claude',
						task: null,
						state: { kind: 'working', sinceMs: attachId, detail: null },
					});
				},
			);

			const host = document.createElement('div');
			document.body.appendChild(host);
			const app = createApp({
				render: () =>
					h(load('ManagerPtyView'), {
						sessionId: 's_remote_idle',
						machine: 'mx_remote_a',
						shortcut: 'Cmd+Shift+T',
					}),
			}).use(i18n);
			app.mount(host);
			await nextTick();
			await Promise.resolve();

			// Flapping closes exhaust MAX_AUTO_REATTACH (3) because stability timer (10s) never fires.
			frameCb!({ type: 'closed', reason: 'idle timeout' });
			await nextTick();
			expect(host.querySelector('.mgr-pty-overlay')).toBeNull();
			jest.advanceTimersByTime(500);
			await nextTick();
			await Promise.resolve();
			expect(mockAttach).toHaveBeenCalledTimes(2);

			frameCb!({ type: 'closed', reason: 'idle timeout' });
			await nextTick();
			jest.advanceTimersByTime(1000);
			await nextTick();
			await Promise.resolve();
			expect(mockAttach).toHaveBeenCalledTimes(3);

			frameCb!({ type: 'closed', reason: 'idle timeout' });
			await nextTick();
			jest.advanceTimersByTime(2000);
			await nextTick();
			await Promise.resolve();
			expect(mockAttach).toHaveBeenCalledTimes(4);

			// 4th immediate close exceeds retry cap and surfaces the closed overlay.
			frameCb!({ type: 'closed', reason: 'idle timeout' });
			await nextTick();
			expect(host.querySelector('.mgr-pty-overlay')).not.toBeNull();

			app.unmount();
			host.remove();
		} finally {
			jest.useRealTimers();
		}
	});
});
