/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import { createManagerStore, type ManagerApi } from '../store';
import type { RoomInfo, RoomRef } from '../types';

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

const loadBanner = (): Component => {
	const filename = join(
		__dirname,
		'..',
		'components',
		'TerminalDraftBanner.vue',
	);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'TerminalDraftBanner' });
	const localRequire = (id: string): unknown => {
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
		id: 'TerminalDraftBanner',
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	return comp;
};

const mountBanner = (props: Record<string, unknown>) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: false,
		locale: 'en',
		messages: { en: { manager } },
	});
	const Banner = loadBanner();
	const app = createApp({ render: () => h(Banner, props) });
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
	machine: 'mx_local',
	session: 's_abcdefghij',
};

const makeApi = (
	rooms: RoomInfo[],
	overrides: Partial<ManagerApi> = {},
): ManagerApi => ({
	rooms: jest.fn().mockResolvedValue(rooms),
	history: jest.fn().mockResolvedValue([]),
	send: jest.fn(),
	commands: jest.fn().mockResolvedValue([]),
	search: jest.fn().mockResolvedValue([]),
	queued: jest.fn().mockResolvedValue([]),
	cancel: jest.fn().mockResolvedValue(true),
	agentModels: jest.fn().mockResolvedValue([]),
	onMessage: jest.fn().mockResolvedValue(() => undefined),
	onActivity: jest.fn().mockResolvedValue(() => undefined),
	audit: jest.fn().mockResolvedValue([]),
	spawn: jest.fn(),
	switchAgent: jest.fn(),
	stop: jest.fn(),
	remove: jest.fn(),
	submitDraft: jest.fn().mockResolvedValue(undefined),
	clearDraft: jest.fn().mockResolvedValue(undefined),
	...overrides,
});

describe('TerminalDraftBanner', () => {
	it('shows Send and Move here when local, idle, and clearable', async () => {
		const onSubmit = jest.fn();
		const onPull = jest.fn();
		const mounted = mountBanner({
			draft: {
				text: 'unsent terminal prompt',
				fingerprint: '0123456789abcdef',
				truncated: false,
				clearable: true,
			},
			state: 'waiting',
			local: true,
			busy: false,
			onSubmit,
			onPull,
		});
		try {
			expect(mounted.host.textContent).toContain('Unsent terminal draft');
			expect(mounted.host.textContent).toContain('unsent terminal prompt');
			const buttons = Array.from(mounted.host.querySelectorAll('button'));
			expect(buttons.map((b) => b.textContent?.trim())).toEqual([
				'Send',
				'Move here',
			]);
			buttons[0].click();
			buttons[1].click();
			await nextTick();
			expect(onSubmit).toHaveBeenCalledTimes(1);
			expect(onPull).toHaveBeenCalledTimes(1);
		} finally {
			mounted.unmount();
		}
	});

	it('shows Copy to input with warning when truncated or working', () => {
		const truncated = mountBanner({
			draft: {
				text: 'clipped...',
				fingerprint: '0123456789abcdef',
				truncated: true,
				clearable: false,
			},
			state: 'waiting',
			local: true,
		});
		try {
			expect(truncated.host.textContent).toContain("won't auto-clear");
			expect(
				Array.from(truncated.host.querySelectorAll('button')).map((b) =>
					b.textContent?.trim(),
				),
			).toEqual(['Send', 'Copy to input']);
		} finally {
			truncated.unmount();
		}

		const working = mountBanner({
			draft: {
				text: 'mid-turn draft',
				fingerprint: '0123456789abcdef',
				truncated: false,
				clearable: false,
			},
			state: 'working',
			local: true,
		});
		try {
			expect(working.host.textContent).toContain('Agent is working');
			expect(
				Array.from(working.host.querySelectorAll('button')).map((b) =>
					b.textContent?.trim(),
				),
			).toEqual(['Send', 'Copy to input']);
		} finally {
			working.unmount();
		}
	});

	it('hides Send and shows Copy to input for remote rooms', () => {
		const remote = mountBanner({
			draft: {
				text: 'remote draft',
				fingerprint: '0123456789abcdef',
				truncated: false,
				clearable: true,
			},
			state: 'waiting',
			local: false,
		});
		try {
			expect(remote.host.textContent).toContain('Remote session');
			expect(
				Array.from(remote.host.querySelectorAll('button')).map((b) =>
					b.textContent?.trim(),
				),
			).toEqual(['Copy to input']);
		} finally {
			remote.unmount();
		}
	});
});

describe('Manager store terminal draft actions', () => {
	it('submits terminal draft with expected fingerprint and refreshes rooms', async () => {
		const api = makeApi([
			{
				room: roomRef,
				title: 'Session',
				state: 'waiting',
				local: true,
				terminal_draft: {
					text: 'send me',
					fingerprint: '0123456789abcdef',
					clearable: true,
				},
			},
		]);
		const store = createManagerStore(api);
		await store.loadRooms();

		await store.submitTerminalDraft(roomRef);
		expect(api.submitDraft).toHaveBeenCalledWith(roomRef, '0123456789abcdef');
		expect(store.error).toBeNull();
	});

	it('pulls clearable idle draft into composer and calls clearDraft', async () => {
		const api = makeApi([
			{
				room: roomRef,
				title: 'Session',
				state: 'waiting',
				local: true,
				terminal_draft: {
					text: 'move me',
					fingerprint: '0123456789abcdef',
					clearable: true,
				},
			},
		]);
		const store = createManagerStore(api);
		await store.loadRooms();
		store.draft.text = 'existing';

		await store.pullTerminalDraft(roomRef);
		expect(store.draft.text).toBe('existing\nmove me');
		expect(api.clearDraft).toHaveBeenCalledWith(roomRef, '0123456789abcdef');
	});

	it('copies without calling clearDraft when truncated or working, and preserves text if clear fails', async () => {
		const truncatedApi = makeApi([
			{
				room: roomRef,
				title: 'Session',
				state: 'waiting',
				local: true,
				terminal_draft: {
					text: 'clipped text',
					fingerprint: '0123456789abcdef',
					truncated: true,
					clearable: false,
				},
			},
		]);
		const s1 = createManagerStore(truncatedApi);
		await s1.loadRooms();
		await s1.pullTerminalDraft(roomRef);
		expect(s1.draft.text).toBe('clipped text');
		expect(truncatedApi.clearDraft).not.toHaveBeenCalled();

		const workingApi = makeApi([
			{
				room: roomRef,
				title: 'Session',
				state: 'working',
				local: true,
				terminal_draft: {
					text: 'busy text',
					fingerprint: '0123456789abcdef',
					clearable: true,
				},
			},
		]);
		const s2 = createManagerStore(workingApi);
		await s2.loadRooms();
		await s2.pullTerminalDraft(roomRef);
		expect(s2.draft.text).toBe('busy text');
		expect(workingApi.clearDraft).not.toHaveBeenCalled();

		const failingApi = makeApi(
			[
				{
					room: roomRef,
					title: 'Session',
					state: 'waiting',
					local: true,
					terminal_draft: {
						text: 'keep me',
						fingerprint: '0123456789abcdef',
						clearable: true,
					},
				},
			],
			{
				clearDraft: jest
					.fn()
					.mockRejectedValue(new Error('terminal input did not clear')),
			},
		);
		const s3 = createManagerStore(failingApi);
		await s3.loadRooms();
		await s3.pullTerminalDraft(roomRef);
		expect(s3.draft.text).toBe('keep me');
		expect(s3.error).toContain('terminal input did not clear');

		const unknownMetaApi = makeApi([
			{
				room: roomRef,
				title: 'Session',
				terminal_draft: {
					text: 'unknown meta',
					fingerprint: '0123456789abcdef',
					clearable: true,
				},
			},
		]);
		const s4 = createManagerStore(unknownMetaApi);
		await s4.loadRooms();
		await s4.pullTerminalDraft(roomRef);
		expect(s4.draft.text).toBe('unknown meta');
		expect(unknownMetaApi.clearDraft).not.toHaveBeenCalled();

		const unknownStateApi = makeApi([
			{
				room: roomRef,
				title: 'Session',
				local: true,
				state: 'starting',
				terminal_draft: {
					text: 'unknown state',
					fingerprint: '0123456789abcdef',
					clearable: true,
				},
			},
		]);
		const s5 = createManagerStore(unknownStateApi);
		await s5.loadRooms();
		await s5.pullTerminalDraft(roomRef);
		expect(s5.draft.text).toBe('unknown state');
		expect(unknownStateApi.clearDraft).not.toHaveBeenCalled();
	});
});
