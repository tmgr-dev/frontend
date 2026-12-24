/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import managerEn from '../../locales/en/manager.json';
import { createManagerStore, type ManagerApi } from '../store';
import { roomKey, type RoomInfo, type RoomRef } from '../types';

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
	if (id === './trust/trustHelpers')
		return require('../components/trust/trustHelpers');
	if (id === '../types') return require('../types');
	if (id.startsWith('../')) return require(join(__dirname, '..', id.slice(3)));
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
});

const mount = (name: string, props: Record<string, unknown>) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const app = createApp({ render: () => h(load(name), props) });
	app.use(i18n);
	app.mount(host);
	return {
		el: host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

const sess = (
	machine: string,
	session: string,
	over: Partial<RoomInfo> = {},
): RoomInfo => ({
	room: { kind: 'session', machine, session },
	title: session,
	state: 'exited',
	local: true,
	...over,
});

const mgr = (machine: string, local = true): RoomInfo => ({
	room: { kind: 'manager', machine },
	title: 'Manager',
	local,
});

describe('ChatList Clear all button in CLOSED header', () => {
	beforeEach(() => {
		localStorage.clear();
	});

	it('shows Clear all when deletable closed sessions exist and emits only deletable keys', async () => {
		const emitted: string[][] = [];
		const localClosed = sess('m1', 's1', { local: true, state: 'exited' });
		const remoteGhost = sess('m1', 's2', {
			local: false,
			state: 'exited',
			can_close: true,
		});
		const remoteLocked = sess('m1', 's3', {
			local: false,
			state: 'exited',
			can_close: false,
		});
		const live = sess('m1', 's4', { local: true, state: 'working' });

		const mounted = mount('ChatList', {
			rooms: [mgr('m1'), live, localClosed, remoteGhost, remoteLocked],
			activeKey: roomKey(mgr('m1').room),
			onClearClosed: (keys: string[]) => emitted.push(keys),
		});
		await nextTick();

		const clearBtn = mounted.el.querySelector<HTMLButtonElement>(
			'.cg button[data-act="clear-closed"]',
		);
		expect(clearBtn).not.toBeNull();
		expect(clearBtn!.textContent?.trim()).toBe('Clear all');

		const toggleBtn = mounted.el.querySelector<HTMLButtonElement>('.cg .ghb');
		expect(toggleBtn?.getAttribute('aria-expanded')).toBe('false');

		clearBtn!.click();
		await nextTick();

		expect(emitted).toEqual([
			[roomKey(localClosed.room), roomKey(remoteGhost.room)],
		]);
		expect(toggleBtn?.getAttribute('aria-expanded')).toBe('false');
		mounted.unmount();
	});

	it('hides Clear all when no closed session in the group is deletable', async () => {
		const remoteLocked = sess('m1', 's1', {
			local: false,
			state: 'exited',
			can_close: false,
		});
		const mounted = mount('ChatList', {
			rooms: [mgr('m1'), remoteLocked],
			activeKey: roomKey(mgr('m1').room),
		});
		await nextTick();

		expect(mounted.el.querySelector('.cg')).not.toBeNull();
		expect(
			mounted.el.querySelector('.cg button[data-act="clear-closed"]'),
		).toBeNull();
		mounted.unmount();
	});
});

describe('ControlDialog clearClosed mode', () => {
	it('renders count, danger Delete all button, and emits confirm/cancel', async () => {
		const onConfirm = jest.fn();
		const onCancel = jest.fn();
		const mounted = mount('ControlDialog', {
			mode: 'clearClosed',
			count: 3,
			onConfirm,
			onCancel,
		});
		await nextTick();

		expect(
			mounted.el.querySelector('#mgr-control-title')?.textContent?.trim(),
		).toBe('Delete 3 closed sessions?');
		const buttons = Array.from(
			mounted.el.querySelectorAll<HTMLButtonElement>('.trust-actions button'),
		);
		expect(buttons[0].textContent?.trim()).toBe('Cancel');
		expect(buttons[1].textContent?.trim()).toBe('Delete all');
		expect(buttons[1].className).toContain('danger');

		buttons[1].click();
		buttons[0].click();
		expect(onConfirm).toHaveBeenCalledTimes(1);
		expect(onCancel).toHaveBeenCalledTimes(1);
		mounted.unmount();
	});
});

describe('store bulk clearClosed', () => {
	const makeApi = (
		roomsRef: { value: RoomInfo[] },
		removeImpl?: (r: RoomRef) => Promise<void>,
	) => {
		const remove = jest.fn(async (room: RoomRef) => {
			if (removeImpl) await removeImpl(room);
			roomsRef.value = roomsRef.value.filter(
				(r) => roomKey(r.room) !== roomKey(room),
			);
		});
		const api: ManagerApi = {
			rooms: jest.fn(async () => roomsRef.value),
			history: jest.fn(async () => []),
			send: jest.fn(),
			search: jest.fn(async () => []),
			commands: jest.fn(async () => []),
			queued: jest.fn(async () => []),
			cancel: jest.fn(async () => true),
			stop: jest.fn(async () => ({ exited: true })),
			remove,
			rename: jest.fn(async () => undefined),
			agentModels: jest.fn(async () => []),
			audit: jest.fn(async () => []),
			spawn: jest.fn(),
			switchAgent: jest.fn(),
			onMessage: jest.fn(async () => () => {}),
			onReceipt: jest.fn(async () => () => {}),
			onActivity: jest.fn(async () => () => {}),
		};
		return { api, remove };
	};

	it('filters out non-deletable/active/manager rooms and deletes all deletable closed sessions', async () => {
		const m = mgr('m1');
		const live = sess('m1', 'live', { local: true, state: 'working' });
		const c1 = sess('m1', 'c1', { local: true, state: 'exited' });
		const c2 = sess('m2', 'c2', {
			local: false,
			state: 'exited',
			can_close: true,
		});
		const locked = sess('m2', 'c3', {
			local: false,
			state: 'exited',
			can_close: false,
		});
		const roomsRef = { value: [m, live, c1, c2, locked] };
		const { api, remove } = makeApi(roomsRef);
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(c1.room));

		store.openClearClosed([
			roomKey(m.room),
			roomKey(live.room),
			roomKey(c1.room),
			roomKey(c2.room),
			roomKey(c2.room),
			roomKey(locked.room),
		]);
		expect(store.control.open).toBe('clearClosed');
		expect(store.control.keys).toEqual([roomKey(c1.room), roomKey(c2.room)]);

		await store.confirmControl();
		expect(remove).toHaveBeenCalledTimes(2);
		expect(remove).toHaveBeenNthCalledWith(1, c1.room);
		expect(remove).toHaveBeenNthCalledWith(2, c2.room);
		expect(store.control.open).toBeNull();
		expect(store.control.keys).toEqual([]);
		expect(store.rooms.map((r) => roomKey(r.room))).toEqual([
			roomKey(m.room),
			roomKey(live.room),
			roomKey(locked.room),
		]);
		expect(store.activeKey).toBe(roomKey(m.room));
	});

	it('surfaces errors cleanly when one session fails while deleting the rest', async () => {
		const m = mgr('m1');
		const c1 = sess('m1', 'c1', { local: true, state: 'exited' });
		const c2 = sess('m2', 'c2', {
			local: false,
			state: 'exited',
			can_close: true,
		});
		const roomsRef = { value: [m, c1, c2] };
		const { api } = makeApi(roomsRef, async (room) => {
			if (room.session === 'c2') throw new Error('runner offline');
		});
		const store = createManagerStore(api);
		await store.loadRooms();

		store.openClearClosed([roomKey(c1.room), roomKey(c2.room)]);
		await store.confirmControl();

		expect(store.control.open).toBe('clearClosed');
		expect(store.control.error).toContain('runner offline');
		expect(store.control.keys).toEqual([roomKey(c2.room)]);
		expect(store.rooms.map((r) => roomKey(r.room))).toEqual([
			roomKey(m.room),
			roomKey(c2.room),
		]);
	});
});
