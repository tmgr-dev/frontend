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
import { roomKey, type RoomInfo, type RoomRef } from '../types';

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
	comp.render = run(toCjs(tpl.code), localRequire).render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === '../types') return require('../types');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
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

const mgrRoom: RoomRef = { kind: 'manager', machine: 'mac' };
const sessA: RoomRef = { kind: 'session', machine: 'mac', session: 'sess-a' };
const sessB: RoomRef = { kind: 'session', machine: 'mac', session: 'sess-b' };

const makeRooms = (): RoomInfo[] => [
	{ room: mgrRoom, title: 'Manager', local: true, manager_running: true },
	{
		room: sessA,
		title: 'Active Alpha',
		agent: 'claude',
		state: 'idle',
		local: true,
		can_restart: true,
	},
	{
		room: sessB,
		title: 'Background Beta',
		agent: 'codex',
		state: 'working',
		local: true,
		can_interrupt: true,
		can_restart: true,
		can_stop: true,
		can_rename: true,
	},
];

describe('ChatList sidebar session actions menu', () => {
	afterEach(() => {
		document.body.innerHTML = '';
	});

	it('opens teleported popover for a non-active session without emitting select', async () => {
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onSelect,
		});

		const moreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		);
		expect(moreBtn).not.toBeNull();
		moreBtn!.click();
		await nextTick();

		expect(onSelect).not.toHaveBeenCalled();

		const pop = document.body.querySelector('.mgr-pop-portal .mh2-popover');
		expect(pop).not.toBeNull();
		expect(pop!.querySelector('.mh2-pop-title')?.textContent).toContain(
			'Background Beta',
		);
		expect(pop!.querySelector('[data-act="switch"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="rename"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="interrupt"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="restart"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="stop"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="force"]')).not.toBeNull();

		unmount();
	});

	it('targets the clicked row session when triggering Stop and Interrupt', async () => {
		const onRoomAction = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onRoomAction,
		});

		const moreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!;

		moreBtn.click();
		await nextTick();
		document.body
			.querySelector<HTMLButtonElement>('.mgr-pop-portal [data-act="stop"]')!
			.click();
		await nextTick();
		expect(onRoomAction).toHaveBeenCalledWith({
			key: roomKey(sessB),
			action: 'stop',
		});
		expect(document.body.querySelector('.mgr-pop-portal')).toBeNull();

		moreBtn.click();
		await nextTick();
		document.body
			.querySelector<HTMLButtonElement>(
				'.mgr-pop-portal [data-act="interrupt"]',
			)!
			.click();
		await nextTick();
		expect(onRoomAction).toHaveBeenCalledWith({
			key: roomKey(sessB),
			action: 'interrupt',
		});

		unmount();
	});

	it('starts inline rename for that row and emits rename with its room key', async () => {
		const onRename = jest.fn();
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onRename,
			onSelect,
		});

		const moreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!;
		moreBtn.click();
		await nextTick();

		document.body
			.querySelector<HTMLButtonElement>('.mgr-pop-portal [data-act="rename"]')!
			.click();
		await nextTick();

		const input = el.querySelector<HTMLInputElement>('input.crow-rename-input');
		expect(input).not.toBeNull();
		expect(input!.value).toBe('Background Beta');

		input!.value = 'Renamed Beta';
		input!.dispatchEvent(new Event('input'));
		input!.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
		);
		await nextTick();

		expect(onRename).toHaveBeenCalledWith({
			key: roomKey(sessB),
			name: 'Renamed Beta',
		});
		expect(onSelect).not.toHaveBeenCalled();

		unmount();
	});

	it('closes the popover on Escape', async () => {
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!.click();
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).not.toBeNull();

		document.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
		);
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).toBeNull();

		unmount();
	});
});

describe('store targeted sidebar actions', () => {
	const makeApi = (over: Partial<ManagerApi> = {}): ManagerApi => ({
		rooms: jest.fn(async () => makeRooms()),
		history: jest.fn(async () => []),
		send: jest.fn(async () => ({
			v: 1 as const,
			room: sessA,
			author: { kind: 'owner' as const, id: 'o' },
			id: 'm1',
			ts_ms: 1,
			kind: 'text' as const,
			body_md: '',
		})),
		commands: jest.fn(async () => []),
		search: jest.fn(async () => []),
		queued: jest.fn(async () => []),
		cancel: jest.fn(async () => true),
		agentModels: jest.fn(async () => []),
		onMessage: jest.fn(async () => () => undefined),
		onActivity: jest.fn(async () => () => undefined),
		audit: jest.fn(async () => []),
		spawn: jest.fn(async () => undefined),
		switchAgent: jest.fn(async () => ({ new_session: { id: 'sess-c' } })),
		stop: jest.fn(async () => ({ exited: true })),
		remove: jest.fn(async () => undefined),
		interrupt: jest.fn(async () => undefined),
		rename: jest.fn(async () => undefined),
		...over,
	});

	it('renameActive, stop, and interrupt target a non-active session when given targetKey', async () => {
		const api = makeApi();
		const store = createManagerStore(api);
		await store.init();
		await store.select(roomKey(sessA));
		expect(store.activeKey).toBe(roomKey(sessA));

		const renamed = await store.renameActive('  New Beta  ', roomKey(sessB));
		expect(renamed).toBe(true);
		expect(api.rename).toHaveBeenCalledWith(sessB, 'New Beta');
		expect(store.activeKey).toBe(roomKey(sessA));

		store.openControl('interrupt', roomKey(sessB));
		expect(store.control.open).toBe('interrupt');
		expect(store.control.key).toBe(roomKey(sessB));
		await store.confirmControl();
		expect(api.interrupt).toHaveBeenCalledWith(sessB);
		expect(store.control.open).toBeNull();

		store.openControl('stop', roomKey(sessB));
		expect(store.control.open).toBe('stop');
		expect(store.control.key).toBe(roomKey(sessB));
		await store.confirmControl();
		expect(api.stop).toHaveBeenCalledWith(sessB, false);
		expect(store.control.open).toBeNull();
		expect(store.activeKey).toBe(roomKey(sessA));
	});

	it('openSwitch + submitSwitch targets a non-active session without changing activeKey', async () => {
		const sessC: RoomRef = {
			kind: 'session',
			machine: 'mac',
			session: 'sess-c',
		};
		const rooms = jest
			.fn()
			.mockResolvedValueOnce(makeRooms())
			.mockResolvedValue([
				...makeRooms(),
				{ room: sessC, title: 'Successor C', agent: 'codex', local: true },
			]);
		const api = makeApi({ rooms });
		const store = createManagerStore(api);
		await store.init();
		await store.select(roomKey(sessA));

		store.openSwitch(roomKey(sessB));
		expect(store.switcher.open).toBe(true);
		expect(store.switcher.key).toBe(roomKey(sessB));
		await store.submitSwitch();
		expect(api.switchAgent).toHaveBeenCalledWith(
			sessB,
			'codex',
			expect.any(String),
		);
		expect(store.switcher.open).toBe(false);
		expect(store.activeKey).toBe(roomKey(sessA));
	});
});
