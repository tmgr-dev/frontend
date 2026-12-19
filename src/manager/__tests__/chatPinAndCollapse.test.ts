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
import {
	roomKey,
	type ManagerMachine,
	type RoomInfo,
	type RoomRef,
} from '../types';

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
const sessClosed: RoomRef = {
	kind: 'session',
	machine: 'mac',
	session: 'sess-c',
};

const makeRooms = (): RoomInfo[] => [
	{ room: mgrRoom, title: 'Manager', local: true, manager_running: true },
	{
		room: sessA,
		title: 'Alpha Task',
		agent: 'claude',
		state: 'working',
		local: true,
	},
	{
		room: sessB,
		title: 'Beta Task',
		agent: 'codex',
		state: 'idle',
		local: true,
	},
	{
		room: sessClosed,
		title: 'Old Closed',
		agent: 'claude',
		state: 'exited',
		local: true,
	},
];

const rowTitles = (el: HTMLElement) =>
	Array.from(el.querySelectorAll('button.crow')).map(
		(b) => b.querySelector('.cn b')?.textContent ?? '',
	);

const activeBtn = (el: HTMLElement) =>
	el.querySelector<HTMLButtonElement>('.ag .agb');

const closedBtn = (el: HTMLElement) =>
	el.querySelector<HTMLButtonElement>('.cg .ghb');

describe('ChatList pin / unpin and collapsible Active section', () => {
	beforeEach(() => {
		localStorage.clear();
		document.body.innerHTML = '';
	});

	afterEach(() => {
		document.body.innerHTML = '';
	});

	it('pins and unpins a session via the row popover without duplication and persists', async () => {
		const onTogglePin = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			unread: { [roomKey(sessB)]: 4 },
			onTogglePin,
		});

		expect(rowTitles(el)).toEqual(['Manager', 'Alpha Task', 'Beta Task']);
		expect(activeBtn(el)?.textContent).toContain('Active (2)');

		const moreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!;
		moreBtn.click();
		await nextTick();

		const pinBtn = document.body.querySelector<HTMLButtonElement>(
			'.mgr-pop-portal [data-act="toggle-pin"]',
		);
		expect(pinBtn).not.toBeNull();
		expect(pinBtn!.textContent).toContain('Pin');
		expect(pinBtn!.getAttribute('aria-pressed')).toBe('false');

		pinBtn!.click();
		await nextTick();

		expect(onTogglePin).toHaveBeenCalledWith(roomKey(sessB));
		expect(localStorage.getItem('tmgr.manager.pinnedRooms')).toBe(
			JSON.stringify([roomKey(sessB)]),
		);

		const titles = rowTitles(el);
		expect(titles).toEqual(['Manager', 'Beta Task', 'Alpha Task']);
		expect(titles.filter((t) => t === 'Beta Task')).toHaveLength(1);
		expect(activeBtn(el)?.textContent).toContain('Active (1)');

		const betaRow = Array.from(el.querySelectorAll('button.crow')).find((b) =>
			b.textContent?.includes('Beta Task'),
		)!;
		expect(betaRow.querySelector('.crow-pin')).not.toBeNull();
		expect(betaRow.querySelector('.ub')?.textContent).toBe('4');

		const pinnedMoreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!;
		pinnedMoreBtn.click();
		await nextTick();

		const unpinBtn = document.body.querySelector<HTMLButtonElement>(
			'.mgr-pop-portal [data-act="toggle-pin"]',
		)!;
		expect(unpinBtn.textContent).toContain('Unpin');
		expect(unpinBtn.getAttribute('aria-pressed')).toBe('true');

		unpinBtn.click();
		await nextTick();

		expect(localStorage.getItem('tmgr.manager.pinnedRooms')).toBe('[]');
		expect(rowTitles(el)).toEqual(['Manager', 'Alpha Task', 'Beta Task']);
		expect(activeBtn(el)?.textContent).toContain('Active (2)');
		expect(el.querySelector('.crow-pin')).toBeNull();

		unmount();
	});

	it('moves a pinned closed session to Pinned without duplicating it in Closed', async () => {
		localStorage.setItem(
			'tmgr.manager.pinnedRooms',
			JSON.stringify([roomKey(sessClosed)]),
		);
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		const titles = rowTitles(el);
		expect(titles).toEqual([
			'Manager',
			'Old Closed',
			'Alpha Task',
			'Beta Task',
		]);
		expect(titles.filter((t) => t === 'Old Closed')).toHaveLength(1);
		expect(closedBtn(el)).toBeNull();

		unmount();
	});

	it('does not offer Pin on the Manager room', async () => {
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		const mgrMore = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(mgrRoom)}"]`,
		)!;
		mgrMore.click();
		await nextTick();

		expect(
			document.body.querySelector('.mgr-pop-portal [data-act="toggle-pin"]'),
		).toBeNull();
		unmount();
	});

	it('collapses and expands the Active section, keeps Pinned visible, shows unread count, and persists', async () => {
		localStorage.setItem(
			'tmgr.manager.pinnedRooms',
			JSON.stringify([roomKey(sessB)]),
		);
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			unread: { [roomKey(sessA)]: 5 },
		});

		expect(activeBtn(el)?.getAttribute('aria-expanded')).toBe('true');
		expect(activeBtn(el)?.textContent).toContain('Active (1)');
		expect(activeBtn(el)?.querySelector('.ub')).toBeNull();
		expect(rowTitles(el)).toEqual(['Manager', 'Beta Task', 'Alpha Task']);

		activeBtn(el)!.click();
		await nextTick();

		expect(activeBtn(el)?.getAttribute('aria-expanded')).toBe('false');
		expect(activeBtn(el)?.querySelector('.chev.cl')).not.toBeNull();
		expect(activeBtn(el)?.querySelector('.ub')?.textContent).toBe('5');
		expect(rowTitles(el)).toEqual(['Manager', 'Beta Task']);
		expect(localStorage.getItem('tmgr.manager.collapsedActive')).toBe('[""]');

		unmount();

		const remounted = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			unread: { [roomKey(sessA)]: 5 },
		});
		expect(activeBtn(remounted.el)?.getAttribute('aria-expanded')).toBe(
			'false',
		);
		expect(rowTitles(remounted.el)).toEqual(['Manager', 'Beta Task']);

		activeBtn(remounted.el)!.click();
		await nextTick();
		expect(activeBtn(remounted.el)?.getAttribute('aria-expanded')).toBe('true');
		expect(activeBtn(remounted.el)?.querySelector('.ub')).toBeNull();
		expect(rowTitles(remounted.el)).toEqual([
			'Manager',
			'Beta Task',
			'Alpha Task',
		]);
		expect(localStorage.getItem('tmgr.manager.collapsedActive')).toBe('[]');
		remounted.unmount();
	});

	it('supports pinning and collapsing Active per machine in machine-grouped mode', async () => {
		const srvMgr: RoomRef = { kind: 'manager', machine: 'srv' };
		const srvSess1: RoomRef = {
			kind: 'session',
			machine: 'srv',
			session: 's1',
		};
		const srvSess2: RoomRef = {
			kind: 'session',
			machine: 'srv',
			session: 's2',
		};
		const machines: ManagerMachine[] = [
			{ machine: 'mac', label: 'Studio', role: 'top', local: true },
			{ machine: 'srv', label: 'Server', role: 'sub' },
		];
		const rooms: RoomInfo[] = [
			...makeRooms(),
			{ room: srvMgr, title: 'Server Manager' },
			{ room: srvSess1, title: 'Server Pinned', agent: 'codex', state: 'idle' },
			{
				room: srvSess2,
				title: 'Server Active',
				agent: 'claude',
				state: 'working',
			},
		];
		localStorage.setItem(
			'tmgr.manager.pinnedRooms',
			JSON.stringify([roomKey(srvSess1)]),
		);

		const { el, unmount } = mountDom('ChatList', { rooms, machines });
		const activeButtons = Array.from(
			el.querySelectorAll<HTMLButtonElement>('.ag .agb'),
		);
		expect(activeButtons).toHaveLength(2);
		expect(activeButtons[1].textContent).toContain('Active (1)');

		const beforeTitles = rowTitles(el);
		expect(beforeTitles.filter((t) => t === 'Server Pinned')).toHaveLength(1);
		expect(beforeTitles).toContain('Server Active');

		activeButtons[1].click();
		await nextTick();

		const afterTitles = rowTitles(el);
		expect(afterTitles).toContain('Server Pinned');
		expect(afterTitles).not.toContain('Server Active');
		expect(afterTitles).toContain('Alpha Task');
		expect(localStorage.getItem('tmgr.manager.collapsedActive')).toBe(
			'["srv"]',
		);

		unmount();
	});

	it('exposes Pin / Unpin in ChatHeader popover and emits toggle-pin', async () => {
		const onTogglePin = jest.fn();
		const { el, unmount } = mountDom('ChatHeader', {
			info: makeRooms()[1],
			pinned: false,
			onTogglePin,
		});

		const trigger = el.querySelector<HTMLButtonElement>(
			'button[data-act="more-actions"]',
		)!;
		trigger.click();
		await nextTick();

		const pinBtn = el.querySelector<HTMLButtonElement>(
			'[data-act="toggle-pin"]',
		);
		expect(pinBtn).not.toBeNull();
		expect(pinBtn!.textContent).toContain('Pin');

		pinBtn!.click();
		await nextTick();
		expect(onTogglePin).toHaveBeenCalledTimes(1);

		unmount();
	});
});
