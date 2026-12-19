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
import managerRu from '../../locales/ru/manager.json';
import {
	buildPopoutUrl,
	CHAT_WINDOW_PREFIX,
	chatWindowLabel,
	formatChatWindowTitle,
	isPopoutClick,
	openManagerChatWindow,
	parsePopoutParams,
} from '../chatWindow';
import { shellColumns } from '../panelWidths';
import { createManagerStore } from '../store';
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
	if (id === '../types') return require('../types');
	if (id === '../chatWindow') return require('../chatWindow');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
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
		title: 'Alpha Task',
		agent: 'claude',
		state: 'waiting',
		local: true,
	},
	{
		room: sessB,
		title: 'Beta Task',
		agent: 'codex',
		state: 'idle',
		local: true,
	},
];

describe('chatWindow helpers', () => {
	test('isPopoutClick detects Cmd+Click on macOS and Ctrl+Click elsewhere', () => {
		expect(isPopoutClick({ button: 0, metaKey: true }, true)).toBe(true);
		expect(isPopoutClick({ button: 0, ctrlKey: true }, true)).toBe(false);
		expect(isPopoutClick({ button: 0, ctrlKey: true }, false)).toBe(true);
		expect(isPopoutClick({ button: 0, metaKey: true }, false)).toBe(false);
		expect(isPopoutClick({ button: 0 }, true)).toBe(false);
		expect(isPopoutClick({ button: 0 }, false)).toBe(false);
		expect(
			isPopoutClick({ button: 0, metaKey: true, shiftKey: true }, true),
		).toBe(false);
		expect(
			isPopoutClick({ button: 0, metaKey: true, altKey: true }, true),
		).toBe(false);
		expect(isPopoutClick({ button: 2, metaKey: true }, true)).toBe(false);
	});

	test('chatWindowLabel is deterministic, sanitized, and distinct per room', () => {
		const a1 = chatWindowLabel('session:mac:sess-a');
		const a2 = chatWindowLabel('session:mac:sess-a');
		const b = chatWindowLabel('session:mac:sess-b');
		const m = chatWindowLabel('manager:mac');
		expect(a1).toBe(a2);
		expect(a1).not.toBe(b);
		expect(a1).not.toBe(m);
		for (const label of [a1, b, m]) {
			expect(label.startsWith(CHAT_WINDOW_PREFIX)).toBe(true);
			expect(label).toMatch(/^manager-chat-[a-z0-9-]+$/);
		}
	});

	test('formatChatWindowTitle prefixes TMGR and falls back', () => {
		expect(formatChatWindowTitle('  Fix   bug\n#42 ')).toBe(
			'TMGR \u2014 Fix bug #42',
		);
		expect(formatChatWindowTitle('   ')).toBe('TMGR \u2014 Manager');
		expect(formatChatWindowTitle(null)).toBe('TMGR \u2014 Manager');
	});

	test('parsePopoutParams and buildPopoutUrl round-trip room key', () => {
		const url = buildPopoutUrl(
			'session:mac-1:sess/a+b',
			'http://localhost:5173/manager.html',
		);
		const parsed = parsePopoutParams(new URL(url).search);
		expect(parsed).toEqual({
			roomKey: 'session:mac-1:sess/a+b',
			popout: true,
		});
		expect(parsePopoutParams('')).toEqual({ roomKey: null, popout: false });
		expect(parsePopoutParams('?room=manager:mac&popout=true')).toEqual({
			roomKey: 'manager:mac',
			popout: true,
		});
	});

	test('openManagerChatWindow falls back to window.open on web', async () => {
		const focus = jest.fn();
		const openSpy = jest
			.spyOn(window, 'open')
			.mockReturnValue({ focus } as unknown as Window);
		await openManagerChatWindow({
			roomKey: 'session:mac:sess-a',
			title: 'Alpha Task',
		});
		expect(openSpy).toHaveBeenCalledTimes(1);
		const [url, name] = openSpy.mock.calls[0];
		expect(String(url)).toContain(
			'manager.html?room=session%3Amac%3Asess-a&popout=1',
		);
		expect(name).toBe(chatWindowLabel('session:mac:sess-a'));
		expect(focus).toHaveBeenCalledTimes(1);
		openSpy.mockRestore();
	});

	test('shellColumns omits left sidebar column when showLeft is false', () => {
		expect(shellColumns(300, 340, 1300, false)).toBe('minmax(0, 1fr) 340px');
		expect(shellColumns(300, 340, 900, false)).toBe('minmax(0, 1fr)');
		expect(shellColumns(300, 340, 1300, true)).toBe(
			'300px minmax(0, 1fr) 340px',
		);
	});

	test('EN and RU locales define openInWindow and toggleSidebar', () => {
		expect(managerEn.header.openInWindow).toBe('Open in new window');
		expect(managerRu.header.openInWindow).toBe('Открыть в новом окне');
		expect(managerEn.header.toggleSidebar).toBeTruthy();
		expect(managerRu.header.toggleSidebar).toBeTruthy();
	});
});

describe('Manager Chat pop-out UI interactions', () => {
	beforeEach(() => {
		localStorage.clear();
		document.body.innerHTML = '';
	});

	test('Cmd/Ctrl+Click on chat row emits open-in-window instead of select', async () => {
		const selected: string[] = [];
		const popped: string[] = [];
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(mgrRoom),
			onSelect: (k: string) => selected.push(k),
			onOpenInWindow: (k: string) => popped.push(k),
		});

		const buttons = Array.from(
			el.querySelectorAll<HTMLButtonElement>('button.crow'),
		);
		const alphaBtn = buttons.find((b) => b.textContent?.includes('Alpha Task'));
		const managerBtn = buttons.find((b) => b.textContent?.includes('Manager'));
		expect(alphaBtn).toBeTruthy();
		expect(managerBtn).toBeTruthy();

		// Plain click selects
		alphaBtn!.dispatchEvent(
			new MouseEvent('click', { bubbles: true, button: 0 }),
		);
		await nextTick();
		expect(selected).toEqual([roomKey(sessA)]);
		expect(popped).toEqual([]);

		// Cmd+Click on macOS / Ctrl+Click on non-Mac pops out without selecting
		const isMac = /mac|darwin/i.test(
			`${navigator.platform ?? ''} ${navigator.userAgent ?? ''}`,
		);
		const popoutInit: MouseEventInit = isMac
			? { bubbles: true, button: 0, metaKey: true }
			: { bubbles: true, button: 0, ctrlKey: true };
		alphaBtn!.dispatchEvent(new MouseEvent('click', popoutInit));
		managerBtn!.dispatchEvent(new MouseEvent('click', popoutInit));
		await nextTick();
		expect(selected).toEqual([roomKey(sessA)]);
		expect(popped).toEqual([roomKey(sessA), roomKey(mgrRoom)]);

		unmount();
	});

	test('Open in new window action works from sidebar row popover and chat header popover', async () => {
		const rowActions: Array<{ key: string; action: string }> = [];
		const list = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(mgrRoom),
			onRoomAction: (p: { key: string; action: string }) => rowActions.push(p),
		});

		const moreBtn = list.el.querySelector<HTMLButtonElement>(
			`[data-act="row-more-actions"][data-room-key="${roomKey(sessA)}"]`,
		);
		expect(moreBtn).toBeTruthy();
		moreBtn!.click();
		await nextTick();

		const rowPopoutBtn = document.body.querySelector<HTMLButtonElement>(
			'[data-act="open-in-window"]',
		);
		expect(rowPopoutBtn).toBeTruthy();
		expect(rowPopoutBtn!.textContent).toContain('Open in new window');
		rowPopoutBtn!.click();
		await nextTick();
		expect(rowActions).toEqual([
			{ key: roomKey(sessA), action: 'open-in-window' },
		]);
		list.unmount();

		const headerPopouts: number[] = [];
		const sidebarToggles: number[] = [];
		const header = mountDom('ChatHeader', {
			info: makeRooms()[1],
			canOpenInWindow: true,
			showSidebarToggle: true,
			sidebarOpen: false,
			onOpenInWindow: () => headerPopouts.push(1),
			onToggleSidebar: () => sidebarToggles.push(1),
		});

		const toggleBtn = header.el.querySelector<HTMLButtonElement>(
			'[data-act="toggle-sidebar"]',
		);
		expect(toggleBtn).toBeTruthy();
		toggleBtn!.click();
		await nextTick();
		expect(sidebarToggles).toEqual([1]);

		const headerMore = header.el.querySelector<HTMLButtonElement>(
			'[data-act="more-actions"]',
		);
		headerMore!.click();
		await nextTick();
		const headerPopoutBtn = header.el.querySelector<HTMLButtonElement>(
			'[data-act="open-in-window"]',
		);
		expect(headerPopoutBtn).toBeTruthy();
		headerPopoutBtn!.click();
		await nextTick();
		expect(headerPopouts).toEqual([1]);
		header.unmount();

		// Hidden in popout window header when canOpenInWindow is false
		const popoutHeader = mountDom('ChatHeader', {
			info: makeRooms()[1],
			canOpenInWindow: false,
		});
		popoutHeader.el
			.querySelector<HTMLButtonElement>('[data-act="more-actions"]')!
			.click();
		await nextTick();
		expect(
			popoutHeader.el.querySelector('[data-act="open-in-window"]'),
		).toBeNull();
		popoutHeader.unmount();
	});

	test('store.init selects initialRoomKey without overwriting saved last room', async () => {
		localStorage.setItem(
			'tmgr.manager.lastRoom.v1',
			JSON.stringify(roomKey(sessA)),
		);
		const rooms = makeRooms();
		const store = createManagerStore({
			rooms: async () => rooms,
			history: async () => [],
			send: async () => {
				throw new Error('unused');
			},
			search: async () => [],
			commands: async () => [],
			queued: async () => [],
			cancel: async () => false,
			onMessage: async () => () => undefined,
			onActivity: async () => () => undefined,
		});

		await store.init({
			initialRoomKey: roomKey(sessB),
			persistPlace: false,
		});

		expect(store.activeKey).toBe(roomKey(sessB));
		expect(localStorage.getItem('tmgr.manager.lastRoom.v1')).toBe(
			JSON.stringify(roomKey(sessA)),
		);
	});

	test('store.init with lockedRoomKey does not fall back to another room when missing', async () => {
		localStorage.setItem(
			'tmgr.manager.lastRoom.v1',
			JSON.stringify(roomKey(sessA)),
		);
		const rooms = makeRooms();
		const store = createManagerStore({
			rooms: async () => rooms,
			history: async () => [],
			send: async () => {
				throw new Error('unused');
			},
			search: async () => [],
			commands: async () => [],
			queued: async () => [],
			cancel: async () => false,
			onMessage: async () => () => undefined,
			onActivity: async () => () => undefined,
		});

		await store.init({
			initialRoomKey: 'session:mac:missing-room',
			lockedRoomKey: 'session:mac:missing-room',
			persistPlace: false,
		});

		expect(store.activeKey).toBeNull();
		await store.select(roomKey(sessA));
		expect(store.activeKey).toBeNull();
		expect(localStorage.getItem('tmgr.manager.lastRoom.v1')).toBe(
			JSON.stringify(roomKey(sessA)),
		);
	});

	test('lockedRoomKey refuses successor resolution and rebindActiveRoom to another key', async () => {
		const handedOffRooms: RoomInfo[] = [
			{ room: mgrRoom, title: 'Manager', local: true, manager_running: true },
			{
				room: sessA,
				title: 'Alpha Task',
				agent: 'claude',
				state: 'exited',
				local: true,
			},
			{
				room: sessB,
				title: 'Alpha Task (Continued)',
				agent: 'codex',
				state: 'working',
				local: true,
				handoff_from: 'sess-a',
			},
		];
		const store = createManagerStore({
			rooms: async () => handedOffRooms,
			history: async () => [],
			send: async () => {
				throw new Error('unused');
			},
			search: async () => [],
			commands: async () => [],
			queued: async () => [],
			cancel: async () => false,
			onMessage: async () => () => undefined,
			onActivity: async () => () => undefined,
		});

		await store.init({
			initialRoomKey: roomKey(sessA),
			lockedRoomKey: roomKey(sessA),
			persistPlace: false,
		});
		expect(store.activeKey).toBe(roomKey(sessA));

		await store.rebindActiveRoom(roomKey(sessA), roomKey(sessB));
		expect(store.activeKey).toBe(roomKey(sessA));
	});
});
