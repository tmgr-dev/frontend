/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import {
	createApp,
	createSSRApp,
	h,
	nextTick,
	reactive,
	type Component,
} from 'vue';
import { createI18n } from 'vue-i18n';
import { renderToString } from 'vue/server-renderer';
import manager from '../../locales/en/manager.json';
import { renderBody } from '../format';
import { speechSynthesisEngine, type TtsEngine } from '../tts/engine';
import { externalVoice } from '../tts/externalVoice';
import { setEngine, speaker } from '../tts/speaker';
import { voicePack, voicePacks } from '../tts/voicePack';
import {
	roomKey,
	type ActivityView,
	type ChatMessage,
	type RoomInfo,
	type SlashCommand,
} from '../types';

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
	messages: { en: { manager } },
});

const render = (name: string, props: Record<string, unknown>, slots = {}) =>
	renderToString(
		createSSRApp({
			render: () => require('vue').h(load(name), props, slots),
		}).use(i18n),
	);

const T0 = new Date(2026, 10, 21, 9, 15).getTime();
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

const mgrRoom = { kind: 'manager' as const, machine: 'mac' };
const sessRoom = { kind: 'session' as const, machine: 'mac', session: 's1' };

const msg = (over: Partial<ChatMessage> & { id: string }): ChatMessage => ({
	v: 1,
	room: mgrRoom,
	author: { kind: 'manager', id: 'm' },
	ts_ms: T0,
	kind: 'text',
	body_md: 'hello',
	...over,
});

const rooms: RoomInfo[] = [
	{
		room: sessRoom,
		title: 'claude · TM-1021',
		agent: 'claude',
		state: 'working',
		context_pct: 71,
		context_tokens: 142_000,
		last: msg({ id: 'l1', room: sessRoom, body_md: 'Running **tests**' }),
	},
	{ room: mgrRoom, title: 'Manager', last: msg({ id: 'l2' }) },
];

describe('manager components', () => {
	it('ChatList puts the pinned Manager room first with ctx, status and unread', async () => {
		const html = await render('ChatList', {
			rooms,
			activeKey: roomKey(sessRoom),
			unread: { [roomKey(sessRoom)]: 3 },
		});
		expect(html.indexOf('Manager')).toBeLessThan(
			html.indexOf('claude · TM-1021'),
		);
		expect(html).toContain('Pinned');
		expect(html).toContain('working');
		expect(html).toContain('<span class="ub">3</span>');
		expect(html).toContain('role="listbox"');
		expect(html).toContain('aria-selected="true"');
		expect(html).toContain('Running tests');
		expect(html).toContain('09:15');
	});

	it('ChatList swaps the unread badge for a context bar when nothing is unread', async () => {
		const html = await render('ChatList', { rooms });
		expect(html).not.toContain('class="ub"');
		expect(html).toContain('class="cbar"');
		expect(html).toContain('title="142k / 200k · 71%"');
	});

	it('ChatList emits the room key when a session row is clicked', () => {
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms,
			activeKey: null,
			onSelect,
		});
		(el.querySelectorAll('button.crow')[1] as HTMLElement).click();
		expect(onSelect).toHaveBeenCalledWith(roomKey(sessRoom));
		unmount();
	});

	it('SwitchAgentDialog chip shows the model label and emits the alias', () => {
		const onUpdate = jest.fn();
		const { el, unmount } = mountDom('SwitchAgentDialog', {
			agent: 'claude',
			model: 'opus',
			models: ['opus', 'sonnet', 'haiku', 'fable'],
			current: 'claude',
			currentModel: 'opus',
			'onUpdate:model': onUpdate,
		});
		const chip = Array.from(
			el.querySelectorAll<HTMLButtonElement>('button.mchip'),
		).find((b) => b.textContent?.trim() === 'Sonnet 5.5');
		expect(chip).toBeDefined();
		chip!.click();
		expect(onUpdate).toHaveBeenCalledWith('sonnet');
		unmount();
	});

	it('ChatList emits the room key when the pinned Manager row is clicked', () => {
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms,
			activeKey: null,
			onSelect,
		});
		(el.querySelectorAll('button.crow')[0] as HTMLElement).click();
		expect(onSelect).toHaveBeenCalledWith(roomKey(mgrRoom));
		unmount();
	});

	it('ChatList shows the no-sessions hint when only the Manager room exists', async () => {
		const html = await render('ChatList', {
			rooms: [{ room: mgrRoom, title: 'Manager' }],
		});
		expect(html).toContain('class="mgr-hint"');
		expect(html).toContain('No sessions yet.');
	});

	describe('ChatList machine groups', () => {
		const subRoom = { kind: 'session' as const, machine: 'srv', session: 's9' };
		const subMgr = { kind: 'manager' as const, machine: 'srv' };
		const grouped: RoomInfo[] = [
			...rooms,
			{ room: subMgr, title: 'Server manager' },
			{ room: subRoom, title: 'codex · review', agent: 'codex' },
		];
		const machines = [
			{ machine: 'mac', label: 'Studio', role: 'top' as const, local: true },
			{ machine: 'srv', label: 'Server', role: 'sub' as const },
		];
		const headers = (el: HTMLElement) =>
			Array.from(el.querySelectorAll<HTMLButtonElement>('button.ghb'));
		const titles = (el: HTMLElement) =>
			Array.from(el.querySelectorAll('button.crow')).map((b) => b.textContent);

		beforeEach(() => localStorage.clear());

		it('keeps the flat list without group headers for a single machine', () => {
			const { el, unmount } = mountDom('ChatList', { rooms });
			expect(el.querySelector('.ghb')).toBeNull();
			expect(el.querySelector('.gplus')).toBeNull();
			unmount();
		});

		it('collapses a machine on header click, shows the hidden count and persists it', async () => {
			const { el, unmount } = mountDom('ChatList', {
				rooms: grouped,
				machines,
			});
			const [, srv] = headers(el);
			expect(srv.getAttribute('aria-expanded')).toBe('true');
			expect(titles(el).join('|')).toContain('codex · review');
			srv.click();
			await nextTick();
			expect(srv.getAttribute('aria-expanded')).toBe('false');
			expect(titles(el).join('|')).not.toContain('codex · review');
			expect(srv.querySelector('.cnt')?.textContent).toBe('1');
			expect(localStorage.getItem('tmgr.manager.collapsedMachines')).toBe(
				'["srv"]',
			);
			srv.click();
			await nextTick();
			expect(srv.querySelector('.cnt')).toBeNull();
			unmount();
		});

		it('restores collapsed machines from storage', () => {
			localStorage.setItem('tmgr.manager.collapsedMachines', '["srv"]');
			const { el, unmount } = mountDom('ChatList', {
				rooms: grouped,
				machines,
			});
			expect(headers(el)[1].getAttribute('aria-expanded')).toBe('false');
			expect(headers(el)[0].getAttribute('aria-expanded')).toBe('true');
			unmount();
		});

		it('expands the group of the active room', () => {
			localStorage.setItem('tmgr.manager.collapsedMachines', '["srv"]');
			const { el, unmount } = mountDom('ChatList', {
				rooms: grouped,
				machines,
				activeKey: roomKey(subRoom),
			});
			expect(headers(el)[1].getAttribute('aria-expanded')).toBe('true');
			expect(titles(el).join('|')).toContain('codex · review');
			unmount();
		});

		it('emits new-session with the machine id without toggling the group', async () => {
			const onNew = jest.fn();
			const { el, unmount } = mountDom('ChatList', {
				rooms: grouped,
				machines,
				'onNew-session': onNew,
			});
			const plus = el.querySelectorAll<HTMLButtonElement>('button.gplus');
			expect(plus[1].getAttribute('aria-label')).toBe(
				'New agent session on Server',
			);
			plus[1].click();
			await nextTick();
			expect(onNew).toHaveBeenCalledWith('srv');
			expect(headers(el)[1].getAttribute('aria-expanded')).toBe('true');
			unmount();
		});
	});

	describe('ChatList closed subgroup', () => {
		const srvMgr = { kind: 'manager' as const, machine: 'srv' };
		const liveRoom = {
			kind: 'session' as const,
			machine: 'srv',
			session: 'l1',
		};
		const deadRoom = {
			kind: 'session' as const,
			machine: 'srv',
			session: 'x1',
		};
		const dead2Room = {
			kind: 'session' as const,
			machine: 'srv',
			session: 'x2',
		};
		const all: RoomInfo[] = [
			...rooms,
			{ room: srvMgr, title: 'Server manager' },
			{ room: deadRoom, title: 'old chat', state: 'exited' },
			{ room: liveRoom, title: 'live chat', state: 'idle' },
			{ room: dead2Room, title: 'older chat', state: 'exited' },
		];
		const machines = [
			{ machine: 'mac', label: 'Studio', role: 'top' as const, local: true },
			{ machine: 'srv', label: 'Server', role: 'sub' as const },
		];
		const rowTitles = (el: HTMLElement) =>
			Array.from(el.querySelectorAll('button.crow')).map((b) => b.textContent);
		const closedBtn = (el: HTMLElement) =>
			el.querySelector<HTMLButtonElement>('.cg .ghb');

		beforeEach(() => localStorage.clear());

		it('hides closed rows behind a collapsed Closed (N) header', () => {
			const { el, unmount } = mountDom('ChatList', { rooms: all, machines });
			expect(closedBtn(el)?.textContent).toContain('Closed (2)');
			expect(closedBtn(el)?.getAttribute('aria-expanded')).toBe('false');
			const joined = rowTitles(el).join('|');
			expect(joined).toContain('live chat');
			expect(joined).not.toContain('old chat');
			unmount();
		});

		it('shows closed rows after live ones when expanded and remembers it', async () => {
			const { el, unmount } = mountDom('ChatList', { rooms: all, machines });
			closedBtn(el)!.click();
			await nextTick();
			expect(closedBtn(el)?.getAttribute('aria-expanded')).toBe('true');
			const list = rowTitles(el);
			const liveAt = list.findIndex((t) => t?.includes('live chat'));
			const deadAt = list.findIndex((t) => t?.includes('old chat'));
			expect(deadAt).toBeGreaterThan(liveAt);
			expect(localStorage.getItem('tmgr.manager.expandedClosed')).toBe(
				'["srv"]',
			);
			unmount();
		});

		it('restores the expanded state from storage', () => {
			localStorage.setItem('tmgr.manager.expandedClosed', '["srv"]');
			const { el, unmount } = mountDom('ChatList', { rooms: all, machines });
			expect(rowTitles(el).join('|')).toContain('older chat');
			unmount();
		});

		it('keeps an active closed session visible without saving the state', async () => {
			const { el, unmount } = mountDom('ChatList', {
				rooms: all,
				machines,
				activeKey: roomKey(deadRoom),
			});
			expect(closedBtn(el)?.getAttribute('aria-expanded')).toBe('true');
			expect(rowTitles(el).join('|')).toContain('old chat');
			closedBtn(el)!.click();
			await nextTick();
			expect(closedBtn(el)?.getAttribute('aria-expanded')).toBe('true');
			expect(localStorage.getItem('tmgr.manager.expandedClosed')).toBeNull();
			unmount();
		});

		it('keeps the Sessions header when every session is closed', () => {
			const onlyClosed: RoomInfo[] = [
				{ room: mgrRoom, title: 'Manager' },
				{ room: srvMgr, title: 'Server manager' },
				{
					room: { ...deadRoom, machine: 'mac' },
					title: 'old',
					state: 'exited',
				},
			];
			const { el, unmount } = mountDom('ChatList', {
				rooms: onlyClosed,
				machines,
			});
			expect(el.querySelector('.sortb')).not.toBeNull();
			unmount();
		});

		it('leaves counts and the machine badge intact', async () => {
			const { el, unmount } = mountDom('ChatList', { rooms: all, machines });
			const headers = Array.from(
				el.querySelectorAll<HTMLButtonElement>('button.ghb'),
			);
			expect(el.querySelector('.cnts')?.textContent).toContain('1 working');
			const srv = headers.find((b) => b.textContent?.includes('Server'))!;
			srv.click();
			await nextTick();
			expect(srv.querySelector('.cnt')?.textContent).toBe('3');
			expect(el.querySelector('.cg')).toBeNull();
			unmount();
		});

		it('groups closed sessions in flat single-machine mode too', () => {
			const flat: RoomInfo[] = [
				...rooms,
				{
					room: { ...deadRoom, machine: 'mac' },
					title: 'old chat',
					state: 'exited',
				},
			];
			const { el, unmount } = mountDom('ChatList', { rooms: flat });
			expect(closedBtn(el)?.textContent).toContain('Closed (1)');
			expect(rowTitles(el).join('|')).not.toContain('old chat');
			unmount();
		});

		it('shows summed unread badge on collapsed Closed header and hides it when expanded', async () => {
			const unread = {
				[roomKey(deadRoom)]: 2,
				[roomKey(dead2Room)]: 1,
			};
			const { el, unmount } = mountDom('ChatList', {
				rooms: all,
				machines,
				unread,
			});
			expect(closedBtn(el)?.querySelector('.ub')?.textContent).toBe('3');
			closedBtn(el)!.click();
			await nextTick();
			expect(closedBtn(el)?.querySelector('.ub')).toBeNull();
			unmount();
		});

		it('omits unread badge on collapsed Closed header when no closed session has unread messages', () => {
			const { el, unmount } = mountDom('ChatList', {
				rooms: all,
				machines,
				unread: { [roomKey(liveRoom)]: 4 },
			});
			expect(closedBtn(el)?.querySelector('.ub')).toBeNull();
			unmount();
		});
	});

	it('ChatList hides the no-sessions hint once a session exists', async () => {
		const html = await render('ChatList', { rooms });
		expect(html).not.toContain('mgr-hint');
	});

	it('ChatList prefixes the preview with You when the owner typed the last runner message', async () => {
		const last = msg({
			id: 'u1',
			room: sessRoom,
			author: { kind: 'session', id: 's1', agent: 'claude' },
			user_turn: true,
			body_md: 'fix the build',
		});
		const html = await render('ChatList', {
			rooms: [{ ...rooms[0], last }],
		});
		expect(html).toContain('You: fix the build');
	});

	it('ChatList shows no You prefix for an agent reply in a session', async () => {
		const last = msg({
			id: 'a1',
			room: sessRoom,
			author: { kind: 'session', id: 's1', agent: 'claude' },
			body_md: 'build is green',
		});
		const html = await render('ChatList', {
			rooms: [{ ...rooms[0], last }],
		});
		expect(html).toContain('build is green');
		expect(html).not.toContain('You: ');
	});

	it('ChatHeader renders one sleek row and shows sub, context and search inside the popover', async () => {
		const a = mountDom('ChatHeader', {
			info: rooms[0],
			sub: 'TM-1021 · Cursor pagination',
			openDecisions: 3,
			artifactCount: 2,
		});
		expect(a.el.querySelector('.mh2-bar')).toBeNull();
		expect(a.el.textContent).toContain('claude · TM-1021');
		expect(a.el.querySelector('[data-attention-badge]')?.textContent).toBe('3');
		a.el.querySelector<HTMLButtonElement>('[data-act="more-actions"]')!.click();
		await nextTick();
		expect(a.el.textContent).toContain('TM-1021 · Cursor pagination');
		expect(a.el.textContent).toContain('142k / 200k · 71%');
		expect(a.el.querySelector('[aria-label="Search in chat"]')).not.toBeNull();
		a.unmount();
	});

	it('ChatHeader shows the agent and model pill only for sessions with a model', async () => {
		const on = await render('ChatHeader', {
			info: { ...rooms[0], agent: 'claude-code', model: 'claude-opus-4-1' },
		});
		expect(on).toContain('Claude Code · opus');
		const codex = await render('ChatHeader', {
			info: {
				...rooms[0],
				agent: 'codex',
				model: 'gpt-5-codex',
				effort: 'high',
				effort_options: ['low', 'high'],
				state: 'waiting',
			},
		});
		expect(codex).toContain('Codex · gpt-5-codex · high');
		const off = await render('ChatHeader', {
			info: { ...rooms[0], model: undefined },
		});
		expect(off).not.toContain('mh2-chip-btn');
		const manager = await render('ChatHeader', {
			info: {
				room: mgrRoom,
				title: 'Manager',
				agent: 'claude-code',
				model: 'claude-opus-4-1',
			},
		});
		expect(manager).not.toContain('mh2-chip-btn');
	});

	it('ChatHeader keeps reasoning effort in the agent popover, locked unless waiting or idle', async () => {
		const onEffort = jest.fn();
		const codex = {
			...rooms[0],
			agent: 'codex',
			model: 'gpt-5-codex',
			effort: 'high',
			effort_options: ['low', 'high'],
			state: 'waiting',
		};
		const a = mountDom('ChatHeader', { info: codex, onEffort });
		a.el.querySelector<HTMLButtonElement>('.mh2-chip-btn')!.click();
		await nextTick();
		const buttons = a.el.querySelectorAll<HTMLButtonElement>(
			'[aria-label="Reasoning effort"] button',
		);
		expect(buttons[1].disabled).toBe(false);
		buttons[0].click();
		expect(onEffort).toHaveBeenCalledWith(
			expect.objectContaining({ target: 'low', current: 'high' }),
		);
		a.unmount();
		const b = mountDom('ChatHeader', { info: { ...codex, state: 'working' } });
		b.el.querySelector<HTMLButtonElement>('.mh2-chip-btn')!.click();
		await nextTick();
		expect(
			b.el.querySelector<HTMLButtonElement>(
				'[aria-label="Reasoning effort"] button',
			)!.disabled,
		).toBe(true);
		expect(b.el.textContent).toContain(
			'Can be changed while the session is waiting or idle.',
		);
		b.unmount();
	});

	it('StatusBar shows scope, chat and Live only when live', async () => {
		const on = await render('StatusBar', {
			scope: 'Personal',
			chat: 'Manager',
			live: true,
		});
		expect(on).toContain('Personal');
		expect(on).toContain('Manager');
		expect(on).toContain('Live');
		const off = await render('StatusBar', { scope: 'Personal', chat: 'M' });
		expect(off).not.toContain('Live');
		expect(off).not.toContain('Do not disturb');
	});

	it('Composer shows the slash argument hint bar only with a hint', async () => {
		const cmd: SlashCommand = {
			name: 'model',
			description: 'Switch model',
			args: '<name>',
			group: 'g',
			dangerous: false,
		};
		const on = await render('Composer', { modelValue: '/model ', hint: cmd });
		expect(on).toContain('hintbar');
		expect(on).toContain('&lt;name&gt;');
		const off = await render('Composer', { modelValue: '' });
		expect(off).not.toContain('hintbar');
	});

	it('ChatHeader shows the Unrestricted badge only for unrestricted rooms', async () => {
		const on = await render('ChatHeader', {
			info: { ...rooms[0], unrestricted: true },
		});
		expect(on).toContain('Unrestricted');
		expect(on).toContain('type into bypass sessions');
		const off = await render('ChatHeader', { info: rooms[0] });
		expect(off).not.toContain('Unrestricted');
	});

	describe('ChatHeader control buttons', () => {
		const openMenu = async (el: HTMLElement) => {
			el.querySelector<HTMLButtonElement>('[data-act="more-actions"]')!.click();
			await nextTick();
		};
		const labels = (el: HTMLElement) =>
			Array.from(el.querySelectorAll<HTMLButtonElement>('.mh2-pop-ctl')).map(
				(b) => b.textContent?.trim(),
			);
		const header = (info: RoomInfo, extra: Record<string, unknown> = {}) =>
			mountDom('ChatHeader', { info, ...extra });

		const menuItem = (el: HTMLElement, label: string) =>
			Array.from(
				el.querySelectorAll<HTMLButtonElement>(
					'.mh2-popover button.mh2-pop-tile, .mh2-popover button.mh2-pop-ctl',
				),
			).find((b) => b.textContent?.trim() === label);
		const typeName = async (el: HTMLElement, value: string) => {
			await openMenu(el);
			el.querySelector<HTMLButtonElement>('[data-act="rename"]')!.click();
			await nextTick();
			const input = el.querySelector<HTMLInputElement>('input.rename-input')!;
			input.value = value;
			input.dispatchEvent(new Event('input'));
			return input;
		};

		it('Rename shows for local sessions only and emits the trimmed name on Enter', async () => {
			const onRename = jest.fn();
			const a = header(rooms[0], { onRename });
			const input = await typeName(a.el, '  api work  ');
			input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
			await nextTick();
			expect(onRename).toHaveBeenCalledWith('api work');
			expect(a.el.querySelector('input.rename-input')).toBeNull();
			a.unmount();
			for (const info of [rooms[1], { ...rooms[0], local: false }]) {
				const b = header(info);
				await openMenu(b.el);
				expect(b.el.querySelector('[data-act="rename"]')).toBeNull();
				b.unmount();
			}
		});

		it('F2 on the title starts a rename', async () => {
			const a = header(rooms[0]);
			a.el
				.querySelector<HTMLElement>('.t')!
				.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2' }));
			await nextTick();
			expect(a.el.querySelector('input.rename-input')).not.toBeNull();
			a.unmount();
		});

		it('popover Rename starts renaming the chat', async () => {
			const a = header(rooms[0]);
			await openMenu(a.el);
			menuItem(a.el, 'Rename')!.click();
			await nextTick();
			expect(a.el.querySelector('input.rename-input')).not.toBeNull();
			a.unmount();
		});

		it('Rename shows for a remote session only when the runner can rename and emits', async () => {
			const onRename = jest.fn();
			const a = header(
				{ ...rooms[0], local: false, can_rename: true },
				{ onRename },
			);
			const input = await typeName(a.el, 'far box');
			input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
			await nextTick();
			expect(onRename).toHaveBeenCalledWith('far box');
			a.unmount();
			const b = header({ ...rooms[0], local: false, can_stop: true });
			await openMenu(b.el);
			expect(b.el.querySelector('[data-act="rename"]')).toBeNull();
			b.unmount();
			const c = header({ ...rooms[1], local: false, can_rename: true });
			await openMenu(c.el);
			expect(c.el.querySelector('[data-act="rename"]')).toBeNull();
			c.unmount();
		});

		it('Escape cancels a rename and blur saves it', async () => {
			const onRename = jest.fn();
			const a = header(rooms[0], { onRename });
			const input = await typeName(a.el, 'cancelled');
			input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
			input.dispatchEvent(new Event('blur'));
			await nextTick();
			expect(onRename).not.toHaveBeenCalled();
			const again = await typeName(a.el, 'saved on blur');
			again.dispatchEvent(new Event('blur'));
			await nextTick();
			expect(onRename).toHaveBeenCalledWith('saved on blur');
			a.unmount();
		});

		it('running local session shows Stop and Force stop in the popover', async () => {
			const { el, unmount } = header(rooms[0]);
			await openMenu(el);
			expect(labels(el)).toEqual(['Stop', 'Force stop']);
			expect(menuItem(el, 'Force stop')).toBeDefined();
			unmount();
		});

		it('Interrupt shows only for a working session that can be interrupted and emits', async () => {
			const onInterrupt = jest.fn();
			const a = header(
				{ ...rooms[0], state: 'working', can_interrupt: true },
				{ onInterrupt },
			);
			await openMenu(a.el);
			expect(labels(a.el)).toEqual(['Interrupt', 'Stop', 'Force stop']);
			menuItem(a.el, 'Interrupt')!.click();
			expect(onInterrupt).toHaveBeenCalledTimes(1);
			a.unmount();
			for (const info of [
				{ ...rooms[0], state: 'working' },
				{ ...rooms[0], state: 'waiting', can_interrupt: true },
				{ ...rooms[0], state: 'exited', can_interrupt: true },
				{ ...rooms[1], state: 'working', can_interrupt: true },
			]) {
				const b = header(info as RoomInfo);
				await openMenu(b.el);
				expect(labels(b.el)).not.toContain('Interrupt');
				b.unmount();
			}
		});

		it('Resume and Delete show for an exited session that can resume and close', async () => {
			const onResume = jest.fn();
			const a = header(
				{ ...rooms[0], state: 'exited', can_resume: true, can_close: true },
				{ onResume },
			);
			await openMenu(a.el);
			expect(labels(a.el)).toEqual(['Resume', 'Delete']);
			menuItem(a.el, 'Resume')!.click();
			expect(onResume).toHaveBeenCalledTimes(1);
			a.unmount();
			const b = header({ ...rooms[0], state: 'working', can_resume: true });
			await openMenu(b.el);
			expect(labels(b.el)).not.toContain('Resume');
			b.unmount();
		});

		it('Restart and Fork live in the popover and emit', async () => {
			const onRestart = jest.fn();
			const onFork = jest.fn();
			const a = header(
				{ ...rooms[0], state: 'working', can_restart: true, can_fork: true },
				{ onRestart, onFork },
			);
			await openMenu(a.el);
			menuItem(a.el, 'Restart')!.click();
			await nextTick();
			await openMenu(a.el);
			menuItem(a.el, 'Fork')!.click();
			expect(onRestart).toHaveBeenCalledTimes(1);
			expect(onFork).toHaveBeenCalledTimes(1);
			a.unmount();
			const b = header({ ...rooms[0], state: 'exited', can_restart: true });
			await openMenu(b.el);
			expect(menuItem(b.el, 'Restart')).toBeUndefined();
			expect(menuItem(b.el, 'Fork')).toBeUndefined();
			b.unmount();
		});

		it('exited local session shows only Delete', async () => {
			const { el, unmount } = header({ ...rooms[0], state: 'exited' });
			await openMenu(el);
			expect(labels(el)).toEqual(['Delete']);
			unmount();
		});

		it('a session without a state yet can be stopped', async () => {
			const { el, unmount } = header({ ...rooms[0], state: undefined });
			await openMenu(el);
			expect(labels(el)).toEqual(['Stop', 'Force stop']);
			unmount();
		});

		it('manager room without manager_running and remote rooms show no controls', async () => {
			for (const info of [
				rooms[1],
				{ ...rooms[0], local: false },
				{ ...rooms[0], state: 'exited', local: false },
			]) {
				const { el, unmount } = header(info);
				await openMenu(el);
				expect(labels(el)).toEqual([]);
				unmount();
			}
		});

		it('buttons emit and busy disables them', async () => {
			const onStop = jest.fn();
			const onForce = jest.fn();
			const onDelete = jest.fn();
			const a = header(rooms[0], { onStop, onForce });
			await openMenu(a.el);
			menuItem(a.el, 'Stop')!.click();
			await nextTick();
			await openMenu(a.el);
			menuItem(a.el, 'Force stop')!.click();
			expect(onStop).toHaveBeenCalledTimes(1);
			expect(onForce).toHaveBeenCalledTimes(1);
			a.unmount();
			const b = header({ ...rooms[0], state: 'exited' }, { onDelete });
			await openMenu(b.el);
			menuItem(b.el, 'Delete')!.click();
			expect(onDelete).toHaveBeenCalledTimes(1);
			b.unmount();
			const c = header(rooms[0], { busy: true });
			await openMenu(c.el);
			for (const btn of c.el.querySelectorAll<HTMLButtonElement>(
				'.mh2-pop-ctl',
			))
				expect(btn.disabled).toBe(true);
			c.unmount();
		});

		it('popover closes on Escape and outside click, and emits quick actions', async () => {
			const onSwitch = jest.fn();
			const onOpenDecisions = jest.fn();
			const onOpenArtifacts = jest.fn();
			const onSearch = jest.fn();
			const onToggleTalk = jest.fn();
			const onPttStart = jest.fn();
			const onPttEnd = jest.fn();
			const a = header(
				{ ...rooms[0], local: true },
				{
					openDecisions: 2,
					artifactCount: 4,
					onSwitch,
					onOpenDecisions,
					onOpenArtifacts,
					onSearch,
					onToggleTalk,
					onPttStart,
					onPttEnd,
				},
			);

			// Escape closes popover
			await openMenu(a.el);
			expect(a.el.querySelector('.mh2-popover')).not.toBeNull();
			document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
			await nextTick();
			expect(a.el.querySelector('.mh2-popover')).toBeNull();

			// Outside pointerdown closes popover
			await openMenu(a.el);
			expect(a.el.querySelector('.mh2-popover')).not.toBeNull();
			document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
			await nextTick();
			expect(a.el.querySelector('.mh2-popover')).toBeNull();

			// Quick actions emit and close
			await openMenu(a.el);
			a.el.querySelector<HTMLButtonElement>('[data-act="switch"]')!.click();
			await nextTick();
			expect(onSwitch).toHaveBeenCalledTimes(1);
			expect(a.el.querySelector('.mh2-popover')).toBeNull();

			await openMenu(a.el);
			a.el
				.querySelector<HTMLButtonElement>('[data-act="open-decisions"]')!
				.click();
			await nextTick();
			expect(onOpenDecisions).toHaveBeenCalledTimes(1);

			await openMenu(a.el);
			a.el
				.querySelector<HTMLButtonElement>('[data-act="open-artifacts"]')!
				.click();
			await nextTick();
			expect(onOpenArtifacts).toHaveBeenCalledTimes(1);

			await openMenu(a.el);
			a.el.querySelector<HTMLButtonElement>('[data-act="search"]')!.click();
			await nextTick();
			expect(onSearch).toHaveBeenCalledTimes(1);

			await openMenu(a.el);
			a.el
				.querySelector<HTMLButtonElement>('[data-act="toggle-talk"]')!
				.click();
			await nextTick();
			expect(onToggleTalk).toHaveBeenCalledTimes(1);

			await openMenu(a.el);
			const pttBtn = a.el.querySelector<HTMLButtonElement>('[data-act="ptt"]')!;
			pttBtn.dispatchEvent(new Event('pointerdown', { bubbles: true }));
			pttBtn.dispatchEvent(new Event('pointerup', { bubbles: true }));
			expect(onPttStart).toHaveBeenCalledTimes(1);
			expect(onPttEnd).toHaveBeenCalledTimes(1);

			// Escape while holding PTT releases it cleanly
			pttBtn.dispatchEvent(new Event('pointerdown', { bubbles: true }));
			document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
			await nextTick();
			expect(onPttStart).toHaveBeenCalledTimes(2);
			expect(onPttEnd).toHaveBeenCalledTimes(2);
			a.unmount();

			// Artifact dot shows when artifactCount > 0 and no decisions/questions
			const b = header(rooms[0], { openDecisions: 0, artifactCount: 2 });
			expect(b.el.querySelector('[data-attention-badge]')).toBeNull();
			expect(b.el.querySelector('[data-artifact-dot]')).not.toBeNull();
			b.unmount();
		});
	});

	describe('ControlDialog', () => {
		it('delete dialog names the chat and says it cannot be undone', async () => {
			const html = await render('ControlDialog', {
				mode: 'delete',
				title: 'claude · TM-1021',
			});
			expect(html).toContain('role="dialog"');
			expect(html).toContain('aria-modal="true"');
			expect(html).toContain('claude · TM-1021');
			expect(html).toContain('cannot be undone');
			expect(html).toContain('runner');
			expect(html).toContain('data-autofocus');
		});

		it.each([
			['interrupt', 'Interrupt this turn?', 'Interrupt', false],
			['stop', 'Stop this session?', 'Stop', true],
			['fork', 'Fork this session?', 'Fork', false],
			['restart', 'Restart this session?', 'Restart', false],
			['force', 'Force stop this chat?', 'Force stop', true],
			['delete', 'Delete this chat?', 'Delete', true],
		])(
			'%s dialog: title, focused Cancel, confirm style',
			(mode, title, label, danger) => {
				const onConfirm = jest.fn();
				const onCancel = jest.fn();
				const a = mountDom('ControlDialog', {
					mode,
					title: 'x',
					onConfirm,
					onCancel,
				});
				expect(a.el.querySelector('h2')!.textContent).toBe(title);
				const buttons = a.el.querySelectorAll('button');
				expect(buttons[0].hasAttribute('data-autofocus')).toBe(true);
				expect(buttons[1].textContent!.trim()).toBe(label);
				expect(buttons[1].classList.contains('danger')).toBe(danger);
				expect(buttons[1].classList.contains('primary')).toBe(!danger);
				buttons[0].click();
				expect(onCancel).toHaveBeenCalledTimes(1);
				expect(onConfirm).not.toHaveBeenCalled();
				buttons[1].click();
				expect(onConfirm).toHaveBeenCalledTimes(1);
				a.unmount();
			},
		);

		it('dialog is described by its body and exposes busy state', () => {
			const a = mountDom('ControlDialog', { mode: 'delete', title: 'x' });
			const dlg = a.el.querySelector('[role="dialog"]')!;
			expect(dlg.getAttribute('aria-describedby')).toBe('mgr-control-body');
			expect(a.el.querySelector('#mgr-control-body')).not.toBeNull();
			expect(dlg.getAttribute('aria-busy')).toBe('false');
			a.unmount();
			const b = mountDom('ControlDialog', {
				mode: 'delete',
				title: 'x',
				busy: true,
			});
			expect(
				b.el.querySelector('[role="dialog"]')!.getAttribute('aria-busy'),
			).toBe('true');
			b.unmount();
		});

		it('cancel while busy shows a hint instead of emitting', async () => {
			const onCancel = jest.fn();
			const a = mountDom('ControlDialog', {
				mode: 'force',
				title: 'x',
				busy: true,
				onCancel,
			});
			a.el.querySelector<HTMLButtonElement>('button[data-autofocus]')!.click();
			await nextTick();
			expect(onCancel).not.toHaveBeenCalled();
			expect(a.el.querySelector('[role="status"]')?.textContent).toContain(
				'please wait',
			);
			a.unmount();
		});

		it('focus returns to the opener when the dialog closes', async () => {
			const opener = document.createElement('button');
			document.body.appendChild(opener);
			opener.focus();
			const a = mountDom('ControlDialog', { mode: 'delete', title: 'x' });
			expect(document.activeElement).not.toBe(opener);
			a.unmount();
			expect(document.activeElement).toBe(opener);
			opener.remove();
		});

		it('force dialog warns about killing the process', async () => {
			const html = await render('ControlDialog', {
				mode: 'force',
				title: 'x',
			});
			expect(html).toContain('Force stop');
			expect(html).toContain('immediately');
		});

		it('confirm and cancel emit, busy disables confirm, error is an alert', async () => {
			const onConfirm = jest.fn();
			const onCancel = jest.fn();
			const a = mountDom('ControlDialog', {
				mode: 'delete',
				title: 'x',
				onConfirm,
				onCancel,
			});
			const [cancel, confirm] = Array.from(
				a.el.querySelectorAll<HTMLButtonElement>('.trust-actions button'),
			);
			cancel.click();
			expect(onCancel).toHaveBeenCalledTimes(1);
			expect(onConfirm).not.toHaveBeenCalled();
			confirm.click();
			expect(onConfirm).toHaveBeenCalledTimes(1);
			a.unmount();
			const b = mountDom('ControlDialog', {
				mode: 'delete',
				title: 'x',
				busy: true,
				error: 'nope',
			});
			const buttons = b.el.querySelectorAll<HTMLButtonElement>(
				'.trust-actions button',
			);
			expect(buttons[1].disabled).toBe(true);
			expect(b.el.querySelector('.mgr-error[role="alert"]')?.textContent).toBe(
				'nope',
			);
			b.unmount();
		});

		it('resume and restart show pre-checked no_sandbox and bypass checkboxes when inherited', () => {
			const onNoSandbox = jest.fn();
			const onBypass = jest.fn();
			const a = mountDom('ControlDialog', {
				mode: 'resume',
				title: 'SYNKLIT-CODEX',
				showNoSandbox: true,
				showBypass: true,
				noSandbox: true,
				bypass: true,
				'onUpdate:no-sandbox': onNoSandbox,
				'onUpdate:bypass': onBypass,
			});
			const ns = a.el.querySelector<HTMLInputElement>(
				'input[data-control-no-sandbox]',
			);
			const bp = a.el.querySelector<HTMLInputElement>(
				'input[data-control-bypass]',
			);
			expect(ns?.checked).toBe(true);
			expect(bp?.checked).toBe(true);
			ns!.click();
			expect(onNoSandbox).toHaveBeenCalledWith(false);
			bp!.click();
			expect(onBypass).toHaveBeenCalledWith(false);
			a.unmount();

			const plain = mountDom('ControlDialog', {
				mode: 'restart',
				title: 'plain',
				showNoSandbox: false,
				showBypass: false,
			});
			expect(
				plain.el.querySelector('input[data-control-no-sandbox]'),
			).toBeNull();
			expect(plain.el.querySelector('input[data-control-bypass]')).toBeNull();
			plain.unmount();
		});
	});

	it('ChatHeader bar and non-renameable title are window drag regions, renameable title and buttons are not', async () => {
		const html = await render('ChatHeader', { info: rooms[0], sub: 'x' });
		expect(html).toMatch(/<div class="mh2" data-tauri-drag-region/);
		expect(html).toMatch(/<div class="t"[^>]*data-tauri-drag-region/);
		expect(html).not.toMatch(/<b[^>]*data-tauri-drag-region/);
		expect(html).not.toMatch(/<button[^>]*data-tauri-drag-region/);

		const mgrHtml = await render('ChatHeader', { info: rooms[1], sub: 'x' });
		expect(mgrHtml).toMatch(/<b data-tauri-drag-region/);
	});

	it('MessageBubble labels a queued owner message and offers Cancel', async () => {
		const html = await render('MessageBubble', {
			message: msg({
				id: 'q1',
				author: { kind: 'owner', id: 'me' },
				body_md: 'Run the tests',
			}),
			queued: true,
		});
		expect(html).toContain('Queued');
		expect(html).toContain('Cancel');
		expect(html).toContain('Waiting for the session to be at its prompt');
	});

	it('MessageBubble keeps an invalid dialog_ref as a plain text message', async () => {
		const html = await render('MessageBubble', {
			message: msg({
				id: 'dref-bad',
				room: mgrRoom,
				author: { kind: 'manager', id: 'm1' },
				body_md: 'Prompt waiting in s1',
				dialog_ref: { session: 's/1', dialog_id: 'nope' },
			}),
		});
		expect(html).toContain('Prompt waiting in s1');
		expect(html).not.toContain('class="dwrap"');
	});

	it('MessageBubble hands a valid dialog_ref to the decision slot', async () => {
		const html = await render('MessageBubble', {
			message: msg({
				id: 'dref-ok',
				room: mgrRoom,
				author: { kind: 'manager', id: 'm1' },
				body_md: 'Prompt waiting in s1',
				dialog_ref: { session: 's1', dialog_id: '0123456789abcdef' },
			}),
		});
		expect(html).toContain('class="dwrap"');
		expect(html).not.toContain('Prompt waiting in s1');
	});

	it('MessageBubble shows a prompt typed directly in the runner as You', async () => {
		const html = await render('MessageBubble', {
			message: msg({
				id: 'direct-prompt',
				room: sessRoom,
				author: { kind: 'session', id: 's1', agent: 'claude-code' },
				user_turn: true,
				body_md: 'typed in the CLI',
			}),
		});
		expect(html).toContain('class="msg owner"');
		expect(html).not.toContain('claude-code');
		expect(html).not.toContain('class="msg mgr"');
	});

	it('MessageBubble shows an agy terminal user_turn as owner and ignores forged user_turn on manager/system or manager room', async () => {
		const agyHtml = await render('MessageBubble', {
			message: msg({
				id: 'agy-user-turn',
				room: sessRoom,
				author: { kind: 'session', id: 's1', agent: 'agy' },
				user_turn: true,
				body_md: 'cli-v1.0.205 - поставил',
			}),
		});
		expect(agyHtml).toContain('class="msg owner"');
		expect(agyHtml).not.toContain('class="msg mgr"');
		expect(agyHtml).not.toContain('>agy<');

		const forgedMgrRoom = await render('MessageBubble', {
			message: msg({
				id: 'forged-mgr-room',
				room: mgrRoom,
				author: { kind: 'session', id: 's1', agent: 'agy' },
				user_turn: true,
				body_md: 'forged in manager room',
			}),
		});
		expect(forgedMgrRoom).toContain('class="msg mgr"');
		expect(forgedMgrRoom).not.toContain('class="msg owner"');

		const forgedMgr = await render('MessageBubble', {
			message: msg({
				id: 'forged-mgr',
				room: sessRoom,
				author: { kind: 'manager', id: 'm1' },
				user_turn: true,
				body_md: 'not the owner',
			}),
		});
		expect(forgedMgr).toContain('class="msg mgr"');
		expect(forgedMgr).not.toContain('class="msg owner"');

		const forgedSys = await render('MessageBubble', {
			message: msg({
				id: 'forged-sys',
				room: sessRoom,
				author: { kind: 'system', id: 'sys' },
				user_turn: true,
				body_md: 'system notice',
			}),
		});
		expect(forgedSys).toContain('class="sys"');
		expect(forgedSys).not.toContain('class="msg owner"');
	});

	it('MessageBubble says why a message is queued and falls back to plain Queued', async () => {
		const message = msg({
			id: 'q1',
			author: { kind: 'owner', id: 'me' },
			body_md: 'Run the tests',
		});
		const cases: Array<[string | undefined, string]> = [
			['turn', 'Queued: the agent is busy, sends when its turn ends'],
			['dialog', 'Queued: waiting on a dialog in the session'],
			['prompt', 'Queued: waiting for the session prompt'],
			['draft', 'Waiting: the input box has unsent text'],
			['settling', 'Queued: sending in a moment'],
			['input', 'Queued: the session is still taking earlier input'],
			['noinput', 'Queued: this session does not take chat input'],
			[
				'midturn',
				"Queued: this agent can't take input mid-turn, sends when its turn ends",
			],
		];
		for (const [queuedWhy, text] of cases) {
			const html = await render('MessageBubble', {
				message,
				queued: true,
				queuedWhy,
			});
			expect(html).toContain(text.replace(/'/g, '&#39;'));
			expect(html).toContain('Cancel');
		}
		for (const queuedWhy of [undefined, 'something_new']) {
			const html = await render('MessageBubble', {
				message,
				queued: true,
				queuedWhy,
			});
			expect(html).not.toContain('Queued:');
			expect(html).toContain('Waiting for the session to be at its prompt');
		}
	});

	it('MessageBubble drops the queue label once the message has left the queue', async () => {
		const html = await render('MessageBubble', {
			message: msg({
				id: 'q1',
				author: { kind: 'owner', id: 'me' },
				body_md: 'Run the tests',
			}),
			queued: false,
		});
		expect(html).not.toContain('Queued');
		expect(html).not.toContain('>Cancel<');
	});

	it('MessageBubble emits cancel-queued with the message id when Cancel is clicked', () => {
		const onCancelQueued = jest.fn();
		const { el, unmount } = mountDom('MessageBubble', {
			message: msg({
				id: 'q1',
				author: { kind: 'owner', id: 'me' },
			}),
			queued: true,
			onCancelQueued,
		});
		(el.querySelector('button.qcancel') as HTMLElement).click();
		expect(onCancelQueued).toHaveBeenCalledWith('q1');
		unmount();
	});

	describe('MessageBubble delivery status', () => {
		const own = msg({ id: 'd1', author: { kind: 'owner', id: 'me' } });
		const states: Array<[Record<string, unknown>, string]> = [
			[{ state: 'sending', remote: true }, 'Sending…'],
			[{ state: 'sent', remote: true }, 'Sent'],
			[
				{ state: 'queued', remote: true },
				'Queued on claude on mac, waiting for the agent',
			],
			[
				{ state: 'queued', remote: true, reason: 'turn' },
				'Queued: the agent is busy, sends when its turn ends',
			],
			[
				{ state: 'queued', remote: true, reason: 'something_new' },
				'Queued on claude on mac, waiting for the agent',
			],
			[{ state: 'delivered', remote: true }, 'Delivered'],
			[
				{ state: 'failed', remote: true, reason: 'busy' },
				'Not delivered: busy',
			],
			[{ state: 'unconfirmed', remote: true }, 'Sent, not confirmed'],
		];

		it.each(states)('renders %j as "%s"', async (delivery, text) => {
			const html = await render('MessageBubble', {
				message: own,
				delivery,
				deliveryWho: 'claude on mac',
			});
			expect(html).toContain(text);
			expect(html).toContain('role="status"');
		});

		it('tells a device with a pending revoke so, naming the machine', async () => {
			const html = await render('MessageBubble', {
				message: own,
				delivery: { state: 'failed', remote: true, reason: 'revoke_pending' },
				deliveryWho: 'claude on mx_1',
				deliveryMachine: 'Studio Mac',
			});
			expect(html).toContain('Device revoke pending on Studio Mac');
			expect(html).not.toContain('revoke_pending');
		});

		it('shows no status line without a delivery', async () => {
			const html = await render('MessageBubble', { message: own });
			expect(html).not.toContain('dlv');
		});

		it('offers Retry for failed and emits retry with the message id', () => {
			const onRetry = jest.fn();
			const { el, unmount } = mountDom('MessageBubble', {
				message: own,
				delivery: { state: 'failed', remote: true, reason: 'x' },
				onRetry,
			});
			const btn = el.querySelector('button.qcancel') as HTMLElement;
			expect(btn.textContent).toContain('Retry');
			btn.click();
			expect(onRetry).toHaveBeenCalledWith('d1');
			unmount();
		});

		it('labels the not-confirmed action Resend with a title about the first copy', async () => {
			const html = await render('MessageBubble', {
				message: own,
				delivery: { state: 'unconfirmed', remote: true },
			});
			expect(html).toContain('Resend');
			expect(html).toContain('The first copy may still arrive');
		});

		it('hides Retry and Resend for a failed mention message', async () => {
			const mention = {
				id: 'd1',
				target: { kind: 'session', machine: 'mx', session: 's1' },
				state: 'queued',
				hop: 0,
			};
			for (const state of ['failed', 'unconfirmed']) {
				const html = await render('MessageBubble', {
					message: { ...own, mention },
					delivery: { state, remote: true },
				});
				expect(html).not.toContain('Retry');
				expect(html).not.toContain('Resend');
			}
		});

		it('hides Retry for sent, delivered and already retried rows', async () => {
			for (const delivery of [
				{ state: 'sent', remote: true },
				{ state: 'delivered', remote: true },
				{ state: 'failed', remote: true, retried: true },
			]) {
				const html = await render('MessageBubble', { message: own, delivery });
				expect(html).not.toContain('Retry');
				expect(html).not.toContain('Resend');
			}
		});
	});

	it('MessageList shows the default empty hint without a custom one', async () => {
		const html = await render('MessageList', { messages: [] });
		expect(html).toContain('No messages in this chat.');
	});

	it('MessageList shows a custom empty hint instead of the default', async () => {
		const html = await render('MessageList', {
			messages: [],
			emptyHint: 'Replies appear from now on.',
		});
		expect(html).toContain('Replies appear from now on.');
		expect(html).not.toContain('No messages in this chat.');
	});

	it('MessageList renders day separator, grouping, reply quote, system and decision slot', async () => {
		const messages = [
			msg({
				id: 'a',
				author: { kind: 'owner', id: 'me' },
				body_md: 'Start it',
			}),
			msg({ id: 'b', ts_ms: T0 + 60_000, body_md: 'On it' }),
			msg({ id: 'c', ts_ms: T0 + 90_000, body_md: 'Done' }),
			msg({
				id: 'd',
				author: { kind: 'owner', id: 'me' },
				ts_ms: T0 + 120_000,
				body_md: 'Thanks',
				reply_to: 'b',
				attachments: [
					{ name: 'log.txt', mime: 'text/plain', size: 2048, sha256: 'x' },
				],
			}),
			msg({
				id: 'e',
				kind: 'system',
				author: { kind: 'system', id: 'sys' },
				body_md: 'Session started',
			}),
			msg({ id: 'f', kind: 'mystery', body_md: 'Unknown kind' }),
			msg({
				id: 'g',
				kind: 'decision',
				decision: { card_id: 'c1' },
				body_md: '',
			}),
		];
		const html = await render(
			'MessageList',
			{ messages, bodyHtml: { b: '<p>On <strong>it</strong></p>' }, now: T0 },
			{
				decision: ({ message }: { message: ChatMessage }) =>
					`CARD:${message.decision?.card_id}`,
			},
		);
		expect(html).toContain('class="day">Today');
		expect(html.match(/class="who"/g)).toHaveLength(2);
		expect(html).toContain('<strong>it</strong>');
		expect(html).toContain('class="qt"');
		expect(html).toContain('log.txt');
		expect(html).toContain('2 KB');
		expect(html).toContain('class="sys"');
		expect(html).toContain('Unknown kind');
		expect(html).toContain('CARD:c1');
		expect(html).toContain('aria-label="Reply"');
		expect(html).toContain('aria-label="Copy"');
	});

	it('MessageList puts each agent message in its own bubble with a titled time under it', async () => {
		const messages = [
			msg({ id: 'a', body_md: 'one' }),
			msg({ id: 'b', ts_ms: T0 + 60_000, body_md: 'two' }),
			msg({ id: 'c', ts_ms: T0 + 120_000, body_md: 'three' }),
			msg({
				id: 'd',
				author: { kind: 'owner', id: 'me' },
				ts_ms: T0 + 180_000,
				body_md: 'ok',
			}),
			msg({ id: 'e', ts_ms: T0 + 20 * 60_000, body_md: 'later' }),
		];
		const html = await render('MessageList', { messages, now: T0 });
		expect(html.match(/class="bubble abub"/g)).toHaveLength(4);
		expect(html.match(/class="who"/g)).toHaveLength(2);
		expect(html.match(/<time datetime="[^"]+" title="[^"]+">/g)).toHaveLength(
			5,
		);
		expect(html.match(/class="day"/g)).toHaveLength(1);
	});

	it('Composer shows reply bar, attachment chips with remove, attach and send', async () => {
		const html = await render('Composer', {
			modelValue: 'hi',
			replyTo: msg({ id: 'b', body_md: 'On it' }),
			attachments: [{ name: 'a.png', mime: 'image/png', size: 1, sha256: 's' }],
		});
		expect(html).toContain('Replying to Manager');
		expect(html).toContain('a.png');
		expect(html).toContain('aria-label="Remove a.png"');
		expect(html).toContain('aria-label="Attach a file"');
		expect(html).toContain('aria-label="Send"');
		expect(html).not.toContain('disabled');
	});

	it('Composer disables send when empty', async () => {
		const html = await render('Composer', { modelValue: '' });
		expect(html).toContain('disabled');
	});

	it('Composer shrinks the input back after the text is cleared on send', async () => {
		const props = reactive({ modelValue: 'line 1\nline 2\nline 3' });
		const mounted = mountDom('Composer', props);
		const ta = mounted.el.querySelector('textarea')!;
		ta.style.height = '120px';
		props.modelValue = '';
		await nextTick();
		await nextTick();
		expect(ta.style.height).toBe('');
		mounted.unmount();
	});

	it('Composer renders inline image thumbnail when preview URL exists and file icon otherwise', async () => {
		const html = await render('Composer', {
			modelValue: '',
			attachments: [
				{ name: 'shot.png', mime: 'image/png', size: 12, sha256: 'sha-img' },
				{
					name: 'doc.pdf',
					mime: 'application/pdf',
					size: 20,
					sha256: 'sha-pdf',
				},
			],
			previews: { 'sha-img': 'blob:thumb-1' },
		});
		expect(html).toContain('src="blob:thumb-1"');
		expect(html).toContain('class="pa-thumb"');
		expect(html).toContain('shot.png');
		expect(html).toContain('doc.pdf');
	});

	it('Composer emits paste with files and prevents default for image/file paste, but leaves plain text paste untouched', async () => {
		const pasted: File[][] = [];
		const mounted = mountDom('Composer', {
			modelValue: '',
			onPaste: (files: File[]) => pasted.push(files),
		});
		const ta = mounted.el.querySelector('textarea')!;

		const textEv = new Event('paste', { bubbles: true, cancelable: true });
		Object.defineProperty(textEv, 'clipboardData', {
			value: {
				items: [{ kind: 'string', type: 'text/plain', getAsFile: () => null }],
				files: [],
				getData: (k: string) => (k === 'text/plain' ? 'hello' : ''),
			},
		});
		ta.dispatchEvent(textEv);
		expect(textEv.defaultPrevented).toBe(false);
		expect(pasted).toEqual([]);

		const img = new File([new Uint8Array([1, 2, 3])], 'image.png', {
			type: 'image/png',
		});
		const imgEv = new Event('paste', { bubbles: true, cancelable: true });
		Object.defineProperty(imgEv, 'clipboardData', {
			value: {
				items: [{ kind: 'file', type: 'image/png', getAsFile: () => img }],
				files: [img],
				getData: () => '',
			},
		});
		ta.dispatchEvent(imgEv);
		expect(imgEv.defaultPrevented).toBe(true);
		expect(pasted).toEqual([[img]]);

		mounted.unmount();
	});

	it('Composer applies markdown list continuation, shortcuts, and respects send/menu/IME guards', async () => {
		const sends: number[] = [];
		let menuOpen = false;
		const props = reactive({
			modelValue: '- first',
			'onUpdate:modelValue': (next: string) => {
				props.modelValue = next;
			},
			onSend: () => sends.push(1),
			onKeydown: (e: KeyboardEvent) => {
				if (menuOpen && (e.key === 'Tab' || e.key === 'Enter')) {
					e.preventDefault();
				}
			},
		});
		const mounted = mountDom('Composer', props);
		const ta = mounted.el.querySelector('textarea')!;

		ta.setSelectionRange(7, 7);
		const shiftEnter = new KeyboardEvent('keydown', {
			key: 'Enter',
			shiftKey: true,
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(shiftEnter);
		await nextTick();
		expect(shiftEnter.defaultPrevented).toBe(true);
		expect(props.modelValue).toBe('- first\n- ');
		expect(ta.selectionStart).toBe(10);
		expect(ta.selectionEnd).toBe(10);
		expect(sends).toEqual([]);

		props.modelValue = 'hello world';
		await nextTick();
		ta.setSelectionRange(0, 5);
		const boldEv = new KeyboardEvent('keydown', {
			key: 'b',
			metaKey: true,
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(boldEv);
		await nextTick();
		expect(boldEv.defaultPrevented).toBe(true);
		expect(props.modelValue).toBe('**hello** world');
		expect(ta.selectionStart).toBe(2);
		expect(ta.selectionEnd).toBe(7);

		menuOpen = true;
		props.modelValue = '- item';
		await nextTick();
		ta.setSelectionRange(6, 6);
		const menuTab = new KeyboardEvent('keydown', {
			key: 'Tab',
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(menuTab);
		await nextTick();
		expect(menuTab.defaultPrevented).toBe(true);
		expect(props.modelValue).toBe('- item');

		const menuComposingEnter = new KeyboardEvent('keydown', {
			key: 'Enter',
			isComposing: true,
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(menuComposingEnter);
		expect(menuComposingEnter.defaultPrevented).toBe(false);
		expect(sends).toEqual([]);

		menuOpen = false;
		const composingEnter = new KeyboardEvent('keydown', {
			key: 'Enter',
			isComposing: true,
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(composingEnter);
		expect(sends).toEqual([]);

		const plainEnter = new KeyboardEvent('keydown', {
			key: 'Enter',
			bubbles: true,
			cancelable: true,
		});
		ta.dispatchEvent(plainEnter);
		expect(plainEnter.defaultPrevented).toBe(true);
		expect(sends).toEqual([1]);

		mounted.unmount();
	});

	it('SlashMenu groups commands, marks the active row and dangerous ones', async () => {
		const commands: SlashCommand[] = [
			{
				name: 'compact',
				description: 'Compact',
				args: '[instructions]',
				group: 'Agent built-ins',
				dangerous: false,
			},
			{
				name: 'clear',
				description: 'Clear history',
				group: 'Agent built-ins',
				dangerous: true,
			},
			{
				name: 'summary',
				description: 'Morning summary',
				group: 'TMGR',
				dangerous: false,
			},
		];
		const html = await render('SlashMenu', { commands, activeIndex: 1 });
		expect(html).toContain('role="listbox"');
		expect(html.match(/role="option"/g)).toHaveLength(3);
		expect(html).toMatch(
			/id="slash-opt-1"[^>]*aria-selected="true"[^>]*class="on"/,
		);
		expect(html).toContain('aria-selected="false"');
		expect(html).toContain('Agent built-ins');
		expect(html).toContain('[instructions]');
		expect(html).toContain('asks you first');
	});

	it('SearchPanel highlights the query and shows the scope toggle', async () => {
		const hit = msg({
			id: 'h',
			room: sessRoom,
			author: { kind: 'session', id: 's1', agent: 'claude' },
			body_md: 'All tests pass',
		});
		const html = await render('SearchPanel', {
			query: 'tests',
			scope: 'chat',
			chatLabel: 'claude · TM-1021',
			hits: [hit],
			roomTitles: { [roomKey(sessRoom)]: 'claude · TM-1021' },
		});
		expect(html).toContain('<mark>tests</mark>');
		expect(html).toContain('1 result');
		expect(html).toContain('In claude · TM-1021');
		expect(html).toMatch(
			/class="sf2 on"[^>]*aria-pressed="true"|aria-pressed="true"[^>]*class="sf2 on"/,
		);
		expect(html).toContain('All chats');
	});

	it('SearchPanel keeps pending filters focusable with aria-disabled and names the group', async () => {
		const html = await render('SearchPanel', {
			query: '',
			pending: ['scopeMe'],
		});
		expect(html).toMatch(/class="sf2 off"[^>]*aria-disabled="true"/);
		expect(html).not.toMatch(/class="sf2 off"[^>]*\sdisabled/);
		expect(html).toContain('Not available yet');
		expect(html).toContain('aria-label="Search filters"');
	});

	it('SearchPanel groups hits per session with a count and folds extra hits', async () => {
		const hits = [1, 2, 3].map((i) =>
			msg({
				id: `h${i}`,
				room: sessRoom,
				author: { kind: 'session', id: 's1', agent: 'claude' },
				body_md: `needle ${i}`,
			}),
		);
		const html = await render('SearchPanel', {
			query: 'needle',
			hits,
			roomTitles: { [roomKey(sessRoom)]: 'claude · TM-1021' },
			roomAgents: { [roomKey(sessRoom)]: 'claude' },
		});
		expect(html).toContain('3 matches');
		expect(html.match(/class="sr"/g)).toHaveLength(2);
		expect(html).toContain('Show 1 more');
		expect(html).toContain('CC');
		expect(html).not.toContain('>?<');
	});

	it('SearchPanel names unknown rooms without showing the raw session id', async () => {
		const html = await render('SearchPanel', {
			query: 'tests',
			hits: [msg({ id: 'x', room: sessRoom, body_md: 'All tests pass' })],
		});
		expect(html).toContain('Closed session');
		expect(html).not.toContain('>s1<');
	});

	it('SearchPanel shows empty states', async () => {
		expect(await render('SearchPanel', { query: '' })).toContain(
			'Search all your chats',
		);
		expect(await render('SearchPanel', { query: 'zzz' })).toContain(
			'No matches',
		);
	});
});

describe('MessageBubble copy buttons', () => {
	const flushMicrotasks = async () => {
		for (let i = 0; i < 5; i++) await Promise.resolve();
	};

	const originalClipboard = Object.getOwnPropertyDescriptor(
		navigator,
		'clipboard',
	);

	beforeEach(() => jest.useFakeTimers());
	afterEach(() => {
		jest.useRealTimers();
		if (originalClipboard) {
			Object.defineProperty(navigator, 'clipboard', originalClipboard);
		} else {
			delete (navigator as { clipboard?: unknown }).clipboard;
		}
	});

	it('copies the code of an agent message and shows Copied for 1.5 s', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		Object.defineProperty(navigator, 'clipboard', {
			value: { writeText },
			configurable: true,
		});
		const m = msg({ id: 'c1', body_md: '```\nconst a = 1;\n```' });
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		const btn = mounted.el.querySelector<HTMLButtonElement>('button.blk-copy');
		expect(btn?.textContent).toBe('Copy');

		btn!.click();
		await flushMicrotasks();
		expect(writeText).toHaveBeenCalledWith('const a = 1;');
		expect(btn!.textContent).toBe('Copied');

		jest.advanceTimersByTime(1500);
		expect(btn!.textContent).toBe('Copy');
		mounted.unmount();
	});

	it('auto-wraps text/md code blocks and toggles Wrap on click', () => {
		const m = msg({
			id: 'wrap-1',
			body_md: '```text\nprose block\n```\n\n```ts\nconst a = 1;\n```',
		});
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		const blocks = mounted.el.querySelectorAll<HTMLElement>('.blk');
		expect(blocks).toHaveLength(2);

		const textWrap =
			blocks[0].querySelector<HTMLButtonElement>('button.blk-wrap')!;
		const tsWrap =
			blocks[1].querySelector<HTMLButtonElement>('button.blk-wrap')!;
		expect(blocks[0].classList.contains('blk-wrapped')).toBe(true);
		expect(textWrap.getAttribute('aria-pressed')).toBe('true');
		expect(blocks[1].classList.contains('blk-wrapped')).toBe(false);
		expect(tsWrap.getAttribute('aria-pressed')).toBe('false');

		textWrap.click();
		expect(blocks[0].classList.contains('blk-wrapped')).toBe(false);
		expect(textWrap.getAttribute('aria-pressed')).toBe('false');

		tsWrap.click();
		expect(blocks[1].classList.contains('blk-wrapped')).toBe(true);
		expect(tsWrap.getAttribute('aria-pressed')).toBe('true');
		mounted.unmount();
	});

	it('adds no copy buttons to owner messages', () => {
		const m = msg({
			id: 'o1',
			author: { kind: 'owner', id: 'me' },
			body_md: '```\nx\n```',
		});
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		expect(mounted.el.querySelector('.blk-copy')).toBeNull();
		mounted.unmount();
	});

	it('emits the message text, not the message object, from the Copy action', () => {
		const onCopy = jest.fn();
		const m = msg({ id: 'c2', body_md: 'hello **world**' });
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
			onCopy,
		});
		mounted.el
			.querySelector<HTMLButtonElement>('.macts button[aria-label="Copy"]')!
			.click();
		expect(onCopy).toHaveBeenCalledWith('hello **world**');
		mounted.unmount();
	});

	it.each(['owner', 'manager'] as const)(
		'opens clicked links in %s messages (app links in-app, others external) and prevents navigation',
		async (kind) => {
			const { invoke } = jest.requireMock('@tauri-apps/api/core') as {
				invoke: jest.Mock;
			};
			invoke.mockReset();
			invoke.mockResolvedValue(undefined);
			const m = msg({
				id: `link-${kind}`,
				author: { kind, id: kind === 'owner' ? 'me' : 'mgr' },
				body_md:
					'[app](http://localhost:3000/x) [task](https://tmgr.dev/tmgrdev/tasks/11541) [mail](mailto:hi@tmgr.dev)',
			});
			const mounted = mountDom('MessageBubble', {
				message: m,
				html: renderBody(m.body_md),
			});
			const links = Array.from(
				mounted.el.querySelectorAll<HTMLAnchorElement>('.txt a[href]'),
			);
			expect(links).toHaveLength(3);
			for (const a of links) {
				const ev = new MouseEvent('click', { bubbles: true, cancelable: true });
				a.dispatchEvent(ev);
				expect(ev.defaultPrevented).toBe(true);
			}
			await flushMicrotasks();
			expect(invoke).toHaveBeenCalledWith('manager_open_external_url', {
				url: 'http://localhost:3000/x',
			});
			expect(invoke).toHaveBeenCalledWith('manager_open_app_link', {
				url: 'https://tmgr.dev/tmgrdev/tasks/11541',
			});
			expect(invoke).not.toHaveBeenCalledWith('manager_open_external_url', {
				url: 'https://tmgr.dev/tmgrdev/tasks/11541',
			});
			expect(invoke).toHaveBeenCalledWith('manager_open_external_url', {
				url: 'mailto:hi@tmgr.dev',
			});
			mounted.unmount();
		},
	);

	it('prevents navigation without calling manager_open_external_url for relative or unsafe links', async () => {
		const { invoke } = jest.requireMock('@tauri-apps/api/core') as {
			invoke: jest.Mock;
		};
		invoke.mockReset();
		const m = msg({
			id: 'link-non-ext',
			body_md: '[rel](/settings) [chip](tmgr://task/11541)',
		});
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		const links = Array.from(
			mounted.el.querySelectorAll<HTMLAnchorElement>('.txt a[href]'),
		);
		expect(links.length).toBeGreaterThanOrEqual(2);
		for (const a of links) {
			const ev = new MouseEvent('click', { bubbles: true, cancelable: true });
			a.dispatchEvent(ev);
			expect(ev.defaultPrevented).toBe(true);
		}
		await flushMicrotasks();
		expect(invoke).not.toHaveBeenCalledWith(
			'manager_open_external_url',
			expect.anything(),
		);
		mounted.unmount();
	});
});

describe('MessageList inline selection actions', () => {
	it.each(['owner', 'manager'] as const)(
		'quotes selected text from a %s message and keeps whole-message Copy',
		async (kind) => {
			const onQuoteSelection = jest.fn();
			const onCopy = jest.fn();
			const m = msg({
				id: 'm_0123456789abcdef0123456789abcdef',
				author: { kind, id: 'a' },
				body_md: 'Hello world',
			});
			const mounted = mountDom('MessageList', {
				messages: [m],
				roomKey: 'room-a',
				onQuoteSelection,
				onCopy,
			});
			await nextTick();
			const body = mounted.el.querySelector<HTMLElement>('.txt')!;
			const range = document.createRange();
			range.setStart(body.firstChild!, 0);
			range.setEnd(body.firstChild!, 5);
			const selection = window.getSelection()!;
			selection.removeAllRanges();
			selection.addRange(range);
			body.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
			await nextTick();
			const wrapper = mounted.el.querySelector<HTMLElement>('.mw')!;
			expect(wrapper.tabIndex).toBe(0);
			expect(wrapper.classList.contains('has-selection')).toBe(true);
			mounted.el
				.querySelector<HTMLButtonElement>('[aria-label="Quote selection"]')!
				.click();
			expect(onQuoteSelection).toHaveBeenCalledWith({
				messageId: m.id,
				roomKey: 'room-a',
				text: 'Hello',
			});
			mounted.el
				.querySelector<HTMLButtonElement>('[aria-label="Copy"]')!
				.click();
			expect(onCopy).toHaveBeenCalledWith('Hello world');
			mounted.unmount();
		},
	);

	it('copies a keyboard-selected excerpt', async () => {
		const onCopy = jest.fn();
		const m = msg({
			id: 'm_0123456789abcdef0123456789abcdef',
			body_md: 'Hello world',
		});
		const mounted = mountDom('MessageList', {
			messages: [m],
			roomKey: 'room-a',
			onCopy,
		});
		await nextTick();
		const body = mounted.el.querySelector<HTMLElement>('.txt')!;
		const range = document.createRange();
		range.selectNodeContents(body);
		const selection = window.getSelection()!;
		selection.removeAllRanges();
		selection.addRange(range);
		body.dispatchEvent(
			new KeyboardEvent('keyup', { bubbles: true, key: 'ArrowRight' }),
		);
		await nextTick();
		const wrapper = mounted.el.querySelector<HTMLElement>('.mw')!;
		wrapper.focus();
		expect(document.activeElement).toBe(wrapper);
		mounted.el
			.querySelector<HTMLButtonElement>('[aria-label="Copy selection"]')!
			.click();
		expect(onCopy).toHaveBeenCalledWith('Hello world');
		mounted.unmount();
	});

	it('clears a cached selection when the active room changes', async () => {
		const m = msg({
			id: 'm_0123456789abcdef0123456789abcdef',
			body_md: 'Hello world',
		});
		const props = reactive({ messages: [m], roomKey: 'room-a' });
		const mounted = mountDom('MessageList', props);
		await nextTick();
		const body = mounted.el.querySelector<HTMLElement>('.txt')!;
		const range = document.createRange();
		range.selectNodeContents(body);
		const selection = window.getSelection()!;
		selection.removeAllRanges();
		selection.addRange(range);
		body.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
		await nextTick();
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).not.toBeNull();
		props.roomKey = 'room-b';
		await nextTick();
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).toBeNull();
		mounted.unmount();
	});

	it('clears a cached excerpt when another element is selected', async () => {
		const m = msg({
			id: 'm_0123456789abcdef0123456789abcdef',
			body_md: 'Hello world',
		});
		const mounted = mountDom('MessageList', {
			messages: [m],
			roomKey: 'room-a',
		});
		await nextTick();
		const body = mounted.el.querySelector<HTMLElement>('.txt')!;
		const selection = window.getSelection()!;
		const range = document.createRange();
		range.selectNodeContents(body);
		selection.removeAllRanges();
		selection.addRange(range);
		body.dispatchEvent(new MouseEvent('pointerup', { bubbles: true }));
		await nextTick();
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).not.toBeNull();
		const other = document.createElement('span');
		other.textContent = 'unrelated text';
		document.body.appendChild(other);
		const outside = document.createRange();
		outside.selectNodeContents(other);
		selection.removeAllRanges();
		selection.addRange(outside);
		document.dispatchEvent(new Event('selectionchange'));
		await nextTick();
		expect(
			mounted.el.querySelector('[aria-label="Quote selection"]'),
		).toBeNull();
		other.remove();
		mounted.unmount();
	});

	it('shows multiple selected excerpts in the composer and supports removing individual or all quotes', async () => {
		const m1 = msg({
			id: 'm_0123456789abcdef0123456789abcdef',
			body_md: 'whole message one',
		});
		const m2 = msg({
			id: 'm_fedcba9876543210fedcba9876543210',
			body_md: 'whole message two',
		});
		const quotes = [
			{
				id: 'q_1',
				sourceId: m1.id,
				roomKey: 'manager',
				preview: 'first selected words',
				block: '> first selected words\n\n',
				prefix: '',
				start: 0,
				source: m1,
			},
			{
				id: 'q_2',
				sourceId: m2.id,
				roomKey: 'manager',
				preview: 'second selected words',
				block: '> second selected words\n\n',
				prefix: '',
				start: 24,
				source: m2,
			},
		];
		const removed: string[] = [];
		let cleared = 0;
		const mounted = mountDom('Composer', {
			replyTo: m2,
			quotes,
			modelValue: '> first selected words\n\n> second selected words\n\nask',
			onRemoveQuote: (id: string) => removed.push(id),
			onClearReply: () => {
				cleared += 1;
			},
		});
		await nextTick();
		const html = mounted.el.innerHTML;
		expect(html).toContain('Quoting');
		expect(html).toContain('first selected words');
		expect(html).toContain('second selected words');
		expect(html).toContain('Clear all quotes');
		expect(html).not.toContain('whole message one');
		expect(html).not.toContain('whole message two');

		const removeButtons =
			mounted.el.querySelectorAll<HTMLButtonElement>('.rbar button');
		expect(removeButtons).toHaveLength(2);
		removeButtons[0].click();
		expect(removed).toEqual(['q_1']);

		const clearAll = mounted.el.querySelector<HTMLButtonElement>('.qclear');
		expect(clearAll).not.toBeNull();
		clearAll!.click();
		expect(cleared).toBe(1);
		mounted.unmount();
	});
});

describe('MessageList scroll behaviour', () => {
	const mounted: Array<() => void> = [];
	const ROW = 100;
	const VIEW = 400;
	const settle = async () => {
		for (let i = 0; i < 3; i++) await nextTick();
	};
	const deferred = () => {
		let resolve: (grew: boolean | null) => void = () => undefined;
		const promise = new Promise<boolean | null>((res) => (resolve = res));
		return { promise, resolve };
	};

	const mountList = (
		initial: ChatMessage[] = long,
		extra: Record<string, unknown> = {},
	) => {
		const state = reactive({
			messages: initial,
			roomKey: 'r1',
			activity: null as ActivityView | null,
		});
		const shownRooms = new Set<string>();
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('MessageList'), {
					messages: state.messages,
					roomKey: state.roomKey,
					activity: state.activity,
					shownRooms,
					...extra,
				}),
		}).use(i18n);
		app.mount(el);
		const scroller = el.querySelector('.scroll') as HTMLElement;
		const rendered = () =>
			(scroller.querySelector('.inner') as HTMLElement).children.length;
		const metrics = {
			extra: 0,
			stored: 0,
			height: () => rendered() * ROW + metrics.extra,
			bottom: () => Math.max(0, metrics.height() - VIEW),
		};
		Object.defineProperties(scroller, {
			scrollHeight: { configurable: true, get: () => metrics.height() },
			clientHeight: { configurable: true, get: () => VIEW },
			scrollTop: {
				configurable: true,
				get: () =>
					(metrics.stored = Math.min(metrics.stored, metrics.bottom())),
				set: (v: number) => {
					metrics.stored = Math.max(0, Math.min(v, metrics.bottom()));
				},
			},
		});
		const scrollTo = (top: number) => {
			scroller.scrollTop = top;
			scroller.dispatchEvent(new Event('scroll'));
		};
		const jump = () =>
			el.querySelector(
				'button.jump:not(.jump-fade-leave-active)',
			) as HTMLButtonElement | null;
		mounted.push(() => {
			app.unmount();
			el.remove();
		});
		return { el, state, scroller, metrics, scrollTo, jump };
	};

	afterEach(() => {
		mounted.splice(0).forEach((unmount) => unmount());
	});

	const row = (i: number) =>
		msg({ id: `m${i}`, ts_ms: T0 + i * 60_000, body_md: `row ${i}` });
	const long = Array.from({ length: 10 }, (_, i) => row(i));
	const older = (id: string) => msg({ id, ts_ms: T0 - 60_000, body_md: id });
	const fromOwner = (id: string, ts = T0 + 90_000) =>
		msg({ id, author: { kind: 'owner', id: 'me' }, ts_ms: ts });
	const fromOther = (id: string, ts = T0 + 90_000) => msg({ id, ts_ms: ts });
	const fromOwnerTurn = (id: string, ts = T0 + 90_000) =>
		msg({
			id,
			room: sessRoom,
			author: { kind: 'session', id: 's1', agent: 'claude' },
			user_turn: true,
			ts_ms: ts,
		});

	it('pins to the last message the first time a chat is shown', async () => {
		const { scroller, metrics } = mountList();
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});

	it('shows the jump button without a badge when scrolled up past 200 px', async () => {
		const { scrollTo, jump, metrics } = mountList(long);
		await settle();
		scrollTo(metrics.bottom() - 300);
		await settle();
		expect(jump()).not.toBeNull();
		expect(jump()?.getAttribute('aria-label')).toBe('Scroll to latest');
		expect(jump()?.querySelector('.jump-n')).toBeNull();
	});

	it('hides the jump button when scrolled up by less than 200 px', async () => {
		const { scrollTo, jump, metrics } = mountList(long);
		await settle();
		scrollTo(metrics.bottom() - 100);
		await settle();
		expect(jump()).toBeNull();
	});

	it('shows no jump button while pinned to the bottom', async () => {
		const { jump } = mountList();
		await settle();
		expect(jump()).toBeNull();
	});

	it('keeps the position and counts arrivals when scrolled up', async () => {
		const { state, scroller, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		expect(scroller.scrollTop).toBe(100);
		expect(jump()?.getAttribute('aria-label')).toBe(
			'Scroll to latest, 1 new message',
		);
		expect(jump()?.querySelector('svg')).not.toBeNull();
		expect(jump()?.querySelector('.jump-n')?.textContent).toBe('1');
	});

	it('does not count own messages and scrolls to them', async () => {
		const { state, scroller, metrics, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOwner('d')];
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
		expect(jump()).toBeNull();
	});

	it('does not count a runner message typed by the owner as an arrival', async () => {
		const { state, scroller, metrics, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOwnerTurn('e')];
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
		expect(jump()).toBeNull();
	});

	it('smooth-scrolls to the bottom and resets the count on click', async () => {
		const { state, scroller, metrics, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		const scrollToSpy = jest.fn();
		(scroller as HTMLElement & { scrollTo: unknown }).scrollTo = scrollToSpy;
		jump()!.click();
		await settle();
		expect(scrollToSpy).toHaveBeenCalledWith({
			top: metrics.height(),
			behavior: 'smooth',
		});
		expect(jump()).toBeNull();
	});

	it('moves focus to the message list after jumping', async () => {
		const { state, scroller, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		(scroller as HTMLElement & { scrollTo: unknown }).scrollTo = jest.fn();
		jump()!.click();
		await settle();
		expect(document.activeElement).toBe(scroller);
	});

	it('ignores mid-animation scroll positions while jumping to the bottom', async () => {
		const { state, scroller, metrics, scrollTo, jump } = mountList();
		await settle();
		scrollTo(100);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		(scroller as HTMLElement & { scrollTo: unknown }).scrollTo = jest.fn();
		jump()!.click();
		await settle();
		scrollTo(300);
		state.messages = [...state.messages, fromOther('d', T0 + 120_000)];
		await settle();
		expect(jump()).toBeNull();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});

	it('stops ignoring scroll positions after the jump timeout', async () => {
		jest.useFakeTimers();
		try {
			const { state, scroller, scrollTo, jump } = mountList();
			await settle();
			scrollTo(100);
			state.messages = [...state.messages, fromOther('c')];
			await settle();
			(scroller as HTMLElement & { scrollTo: unknown }).scrollTo = jest.fn();
			jump()!.click();
			await settle();
			jest.advanceTimersByTime(600);
			scrollTo(300);
			state.messages = [...state.messages, fromOther('d', T0 + 120_000)];
			await settle();
			expect(jump()?.getAttribute('aria-label')).toBe(
				'Scroll to latest, 1 new message',
			);
		} finally {
			jest.useRealTimers();
		}
	});

	it('requests older history once while busy and keeps the position', async () => {
		const page = deferred();
		const loadOlder = jest.fn(() => page.promise);
		const { state, scroller, scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		scrollTo(0);
		expect(loadOlder).toHaveBeenCalledTimes(1);
		state.messages = [older('z'), ...state.messages];
		page.resolve(true);
		await settle();
		expect(scroller.scrollTop).toBe(100);
	});

	it('keeps the anchor when a row arrives at the bottom before the older page', async () => {
		const page = deferred();
		const loadOlder = jest.fn(() => page.promise);
		const { state, scroller, scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		state.messages = [older('z'), ...state.messages];
		await settle();
		page.resolve(true);
		await settle();
		expect(scroller.scrollTop).toBe(100);
	});

	it('re-pins to the bottom when older rows are prepended while pinned', async () => {
		const { state, scroller, metrics } = mountList();
		await settle();
		state.messages = [older('z'), ...state.messages];
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});

	it('keeps the bottom when rows grow without a message change while pinned', async () => {
		const callbacks: Array<() => void> = [];
		const holder = globalThis as { ResizeObserver?: unknown };
		const original = holder.ResizeObserver;
		holder.ResizeObserver = class {
			constructor(callback: () => void) {
				callbacks.push(callback);
			}
			observe() {}
			unobserve() {}
			disconnect() {}
		};
		try {
			const { metrics, scroller } = mountList();
			await settle();
			metrics.extra = 50;
			callbacks.forEach((callback) => callback());
			await settle();
			expect(scroller.scrollTop).toBe(metrics.bottom());
		} finally {
			holder.ResizeObserver = original;
		}
	});

	it('stops requesting history after a page adds nothing', async () => {
		const loadOlder = jest.fn(async () => false);
		const { scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		await settle();
		scrollTo(0);
		await settle();
		expect(loadOlder).toHaveBeenCalledTimes(1);
	});

	it('keeps history retryable after a null (failed) page result', async () => {
		const loadOlder = jest
			.fn()
			.mockResolvedValueOnce(null)
			.mockResolvedValueOnce(false);
		const { scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		await settle();
		scrollTo(0);
		await settle();
		scrollTo(0);
		await settle();
		expect(loadOlder).toHaveBeenCalledTimes(2);
	});

	it('keeps history retryable after a rejected page request', async () => {
		const loadOlder = jest
			.fn()
			.mockRejectedValueOnce(new Error('offline'))
			.mockResolvedValueOnce(false);
		const { scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		await settle();
		scrollTo(0);
		await settle();
		expect(loadOlder).toHaveBeenCalledTimes(2);
	});

	it('counts an arrival from someone else during loadOlder', async () => {
		const page = deferred();
		const { state, scrollTo, jump } = mountList(long, {
			loadOlder: jest.fn(() => page.promise),
		});
		await settle();
		scrollTo(0);
		state.messages = [...state.messages, fromOther('c')];
		await settle();
		page.resolve(false);
		await settle();
		expect(jump()?.getAttribute('aria-label')).toBe(
			'Scroll to latest, 1 new message',
		);
	});

	it('pins to the bottom for an own message that arrives during loadOlder', async () => {
		const page = deferred();
		const { state, scroller, metrics, scrollTo } = mountList(long, {
			loadOlder: jest.fn(() => page.promise),
		});
		await settle();
		scrollTo(0);
		state.messages = [...state.messages, fromOwner('d')];
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
		page.resolve(false);
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});

	it('ignores a stale history result after leaving and returning to the room', async () => {
		const first = deferred();
		const second = deferred();
		const loadOlder = jest
			.fn()
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);
		const { state, scroller, scrollTo } = mountList(long, { loadOlder });
		await settle();
		scrollTo(0);
		state.roomKey = 'r2';
		await settle();
		state.roomKey = 'r1';
		await settle();
		scrollTo(0);
		expect(loadOlder).toHaveBeenCalledTimes(2);
		first.resolve(false);
		await settle();
		scrollTo(0);
		expect(loadOlder).toHaveBeenCalledTimes(2);
		second.resolve(true);
		await settle();
		scrollTo(0);
		expect(loadOlder).toHaveBeenCalledTimes(3);
		expect(scroller).toBeDefined();
	});

	it('scrolls to the bottom on first visit even when the room was empty before', async () => {
		const { state, scroller, metrics } = mountList([]);
		await settle();
		state.roomKey = 'r2';
		await settle();
		state.roomKey = 'r1';
		await settle();
		state.messages = long;
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});

	it('restores the scroll position of a revisited room', async () => {
		const { state, scroller, scrollTo } = mountList();
		await settle();
		scrollTo(200);
		state.roomKey = 'r2';
		state.messages = [row(20)];
		await settle();
		expect(scroller.scrollTop).toBe(0);
		state.roomKey = 'r1';
		state.messages = long;
		await settle();
		expect(scroller.scrollTop).toBe(200);
	});

	it('pins a revisited room that was left at the bottom', async () => {
		const { state, scroller, metrics } = mountList();
		await settle();
		state.roomKey = 'r2';
		state.messages = [row(20)];
		await settle();
		state.roomKey = 'r1';
		state.messages = long;
		await settle();
		expect(scroller.scrollTop).toBe(metrics.bottom());
	});
});

describe('MessageBubble speak button', () => {
	const flush = () => nextTick();
	const fakeEngine = (available = true) => {
		const calls: Array<{
			hooks: { onEnd(): void; onError(reason: string): void };
		}> = [];
		const engine: TtsEngine = {
			id: 'fake',
			isAvailable: () => available,
			speak: (_chunks, _lang, hooks) => {
				calls.push({ hooks });
			},
			stop: jest.fn(),
		};
		return { engine, calls };
	};
	const speakBtn = (el: HTMLElement) =>
		el.querySelector<HTMLButtonElement>('.macts button[aria-pressed]');

	afterEach(() => setEngine(speechSynthesisEngine));

	it('shows a toggle for an agent reply with text and reads it aloud', async () => {
		const fake = fakeEngine();
		setEngine(fake.engine);
		const mounted = mountDom('MessageBubble', {
			message: msg({ id: 's1', body_md: 'Hello there.' }),
			html: renderBody('Hello there.'),
		});
		const btn = speakBtn(mounted.el);
		expect(btn?.getAttribute('aria-pressed')).toBe('false');
		expect(btn?.getAttribute('aria-label')).toBe('Speak');

		btn!.click();
		await flush();
		expect(speakBtn(mounted.el)?.getAttribute('aria-pressed')).toBe('true');
		expect(speakBtn(mounted.el)?.getAttribute('aria-label')).toBe(
			'Stop speaking',
		);

		speakBtn(mounted.el)!.click();
		await flush();
		expect(speakBtn(mounted.el)?.getAttribute('aria-pressed')).toBe('false');
		mounted.unmount();
	});

	it('shows the no-voice message as the title', async () => {
		const fake = fakeEngine();
		setEngine(fake.engine);
		const mounted = mountDom('MessageBubble', {
			message: msg({ id: 's2', body_md: 'Привет.' }),
			html: renderBody('Привет.'),
		});
		speakBtn(mounted.el)!.click();
		fake.calls[0].hooks.onError('no-voice');
		await flush();
		expect(speakBtn(mounted.el)?.getAttribute('title')).toBe(
			'No voice for this language',
		);
		mounted.unmount();
	});

	it('is hidden for owner messages, decisions, empty text and an unavailable engine', () => {
		setEngine(fakeEngine().engine);
		const owner = mountDom('MessageBubble', {
			message: msg({
				id: 'o2',
				author: { kind: 'owner', id: 'me' },
				body_md: 'mine',
			}),
			html: renderBody('mine'),
		});
		expect(speakBtn(owner.el)).toBeNull();
		owner.unmount();

		const decision = mountDom('MessageBubble', {
			message: msg({ id: 'd1', kind: 'decision', body_md: 'Pick one' }),
		});
		expect(speakBtn(decision.el)).toBeNull();
		decision.unmount();

		const empty = mountDom('MessageBubble', {
			message: msg({ id: 'e1', body_md: '  ' }),
		});
		expect(speakBtn(empty.el)).toBeNull();
		empty.unmount();

		setEngine(fakeEngine(false).engine);
		const unavailable = mountDom('MessageBubble', {
			message: msg({ id: 'u1', body_md: 'Hello.' }),
			html: renderBody('Hello.'),
		});
		expect(speakBtn(unavailable.el)).toBeNull();
		unavailable.unmount();
	});
});

describe('live tool activity UI', () => {
	it('MessageBubble lists the used tools as plain text in a collapsed details element', () => {
		const { el, unmount } = mountDom('MessageBubble', {
			message: msg({ id: 'a1' }),
			tools: ['Read: x.ts', '<img src=x onerror=alert(1)>'],
		});
		const details = el.querySelector('details.tools') as HTMLDetailsElement;
		expect(details.open).toBe(false);
		expect(details.querySelector('summary')?.textContent).toBe(
			'Tools used (2)',
		);
		const items = [...details.querySelectorAll('li')].map(
			(li) => li.textContent,
		);
		expect(items).toEqual(['Read: x.ts', '<img src=x onerror=alert(1)>']);
		expect(details.querySelector('img')).toBeNull();
		unmount();
	});

	it('MessageBubble opens the tools list and shows outputs inline when a call has output', () => {
		const { el, unmount } = mountDom('MessageBubble', {
			message: msg({ id: 'a1' }),
			tools: ['Bash: ls', 'Read: x.ts'],
			calls: [
				{
					n: 1,
					name: 'Bash',
					summary: 'ls -la <img src=x onerror=alert(1)>',
					result: 'file1\nfile2',
				},
				{ n: 2, name: 'Read', summary: '/a/x.ts' },
			],
		});
		const details = el.querySelector('details.tools') as HTMLDetailsElement;
		const rows = [...details.querySelectorAll('li.call')];
		expect(rows).toHaveLength(2);
		expect(rows[0].querySelector('.call-name')?.textContent).toBe('Bash');
		expect(rows[0].querySelector('code.call-sum')?.textContent).toBe(
			'ls -la <img src=x onerror=alert(1)>',
		);
		expect(details.querySelector('img')).toBeNull();
		expect(details.open).toBe(true);
		expect(rows[0].querySelector('.call-box pre.call-out')?.textContent).toBe(
			'file1\nfile2',
		);
		expect(rows[1].querySelector('pre')).toBeNull();
		expect(rows[1].querySelector('.call-expand')).toBeNull();
		(rows[0].querySelector('button') as HTMLButtonElement).click();
		return Promise.resolve()
			.then(() => Promise.resolve())
			.then(() => {
				expect(rows[0].classList.contains('open')).toBe(true);
				unmount();
			});
	});

	it('ToolCallList colors diff lines and opens the full output in a dialog closed by Escape', async () => {
		const { el, unmount } = mountDom('ToolCallList', {
			calls: [
				{
					n: 1,
					name: 'Edit',
					summary: '~/p/a.rs',
					diff: ' fn a() {\n-    1\n+    2\n@@\n+<img src=x onerror=alert(1)>',
				},
			],
		});
		const lines = [...el.querySelectorAll('.call-box .dl')];
		expect(lines.map((l) => l.className)).toEqual([
			'dl dl-ctx',
			'dl dl-del',
			'dl dl-add',
			'dl dl-hunk',
			'dl dl-add',
		]);
		expect(lines[4].textContent).toBe('+<img src=x onerror=alert(1)>');
		expect(el.querySelector('img')).toBeNull();
		expect(el.querySelector('[role="dialog"]')).toBeNull();
		(el.querySelector('.call-expand') as HTMLButtonElement).click();
		await Promise.resolve();
		const dialog = el.querySelector('[role="dialog"]') as HTMLElement;
		expect(dialog).not.toBeNull();
		expect(dialog.querySelector('h2')?.textContent).toBe('Edit');
		expect(dialog.querySelectorAll('.dl')).toHaveLength(5);
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		await Promise.resolve();
		expect(el.querySelector('[role="dialog"]')).toBeNull();
		unmount();
	});

	it('MessageBubble keeps the tools list collapsed when no call has output', () => {
		const { el, unmount } = mountDom('MessageBubble', {
			message: msg({ id: 'a1' }),
			tools: ['Read: x.ts'],
			calls: [{ n: 1, name: 'Read', summary: '/a/x.ts' }],
		});
		const details = el.querySelector('details.tools') as HTMLDetailsElement;
		expect(details.open).toBe(false);
		unmount();
	});

	it('MessageBubble shows agy and Codex tool details inline and expands a long one without a result', () => {
		const long = `cargo test -p tmgr-runner -- ${'x'.repeat(150)}`;
		const { el, unmount } = mountDom('MessageBubble', {
			message: msg({ id: 'a1' }),
			tools: ['run_command: cargo test', 'apply_patch: a.rs'],
			calls: [
				{ n: 1, name: 'run_command', summary: long },
				{ n: 2, name: 'apply_patch', summary: 'Update ~/p/src/a.rs' },
				{ n: 3, name: 'swarm_wait' },
			],
		});
		const rows = [...el.querySelectorAll('li.call')];
		expect(rows).toHaveLength(3);
		expect(rows[0].querySelector('.call-name')?.textContent).toBe(
			'run_command',
		);
		expect(rows[0].querySelector('code.call-sum')?.textContent).toBe(long);
		expect(rows[1].querySelector('code.call-sum')?.textContent).toBe(
			'Update ~/p/src/a.rs',
		);
		expect(rows[2].querySelector('code.call-sum')).toBeNull();
		expect(
			(rows[2].querySelector('button') as HTMLButtonElement).disabled,
		).toBe(true);
		(rows[0].querySelector('button') as HTMLButtonElement).click();
		return Promise.resolve()
			.then(() => Promise.resolve())
			.then(() => {
				expect(rows[0].classList.contains('open')).toBe(true);
				expect(rows[0].querySelector('pre')).toBeNull();
				unmount();
			});
	});

	it('MessageBubble shows no tools list without tools or for owner messages', () => {
		const none = mountDom('MessageBubble', { message: msg({ id: 'a2' }) });
		expect(none.el.querySelector('details.tools')).toBeNull();
		none.unmount();
		const owner = mountDom('MessageBubble', {
			message: msg({ id: 'a3', author: { kind: 'owner', id: 'me' } }),
			tools: ['Read: x.ts'],
		});
		expect(owner.el.querySelector('details.tools')).toBeNull();
		owner.unmount();
	});

	it('MessageList shows the live line only while working, with the current label or a fallback', async () => {
		const html = (activity: ActivityView | null) =>
			render('MessageList', { messages: [msg({ id: 'a1' })], activity });
		const live = await html({
			state: 'working',
			current: 'Bash: cargo test',
			used: ['Bash: cargo test'],
		});
		expect(live).toContain('class="live"');
		expect(live).toContain('aria-live="polite"');
		expect(live).toContain('Bash: cargo test');
		const fallback = await html({ state: 'working', current: null, used: [] });
		expect(fallback).toContain('Working…');
		expect(await html(null)).not.toContain('class="live"');
	});

	describe('pinned scrolling', () => {
		const ROW = 100;
		const VIEW = 400;
		const settle = async () => {
			for (let i = 0; i < 3; i++) await nextTick();
		};
		const working: ActivityView = {
			state: 'working',
			current: 'Read: x.ts',
			used: ['Read: x.ts'],
		};

		const mountScrolled = () => {
			const state = reactive({
				activity: null as ActivityView | null,
			});
			const messages = Array.from({ length: 10 }, (_, i) =>
				msg({ id: `m${i}`, ts_ms: T0 + i * 60_000 }),
			);
			const el = document.createElement('div');
			document.body.appendChild(el);
			const app = createApp({
				render: () =>
					h(load('MessageList'), {
						messages,
						roomKey: 'r1',
						shownRooms: new Set<string>(),
						activity: state.activity,
					}),
			}).use(i18n);
			app.mount(el);
			const scroller = el.querySelector('.scroll') as HTMLElement;
			let stored = 0;
			const height = () =>
				(scroller.querySelector('.inner') as HTMLElement).children.length * ROW;
			Object.defineProperties(scroller, {
				scrollHeight: { configurable: true, get: height },
				clientHeight: { configurable: true, get: () => VIEW },
				scrollTop: {
					configurable: true,
					get: () => (stored = Math.min(stored, Math.max(0, height() - VIEW))),
					set: (v: number) => {
						stored = Math.max(0, Math.min(v, Math.max(0, height() - VIEW)));
					},
				},
			});
			return { el, app, state, scroller, height };
		};

		it('a live line appearing and disappearing does not move or unpin a scrolled-up list', async () => {
			const { el, app, state, scroller } = mountScrolled();
			await settle();
			scroller.scrollTop = 100;
			scroller.dispatchEvent(new Event('scroll'));
			state.activity = working;
			await settle();
			expect(el.querySelector('.live')).not.toBeNull();
			expect(scroller.scrollTop).toBe(100);
			expect(el.querySelector('.jump-n')).toBeNull();
			state.activity = null;
			await settle();
			expect(el.querySelector('.live')).toBeNull();
			expect(scroller.scrollTop).toBe(100);
			app.unmount();
			el.remove();
		});

		it('stays pinned to the bottom across a live line', async () => {
			const { el, app, state, scroller, height } = mountScrolled();
			await settle();
			const bottom = () => height() - VIEW;
			expect(scroller.scrollTop).toBe(bottom());
			state.activity = working;
			await settle();
			state.activity = null;
			await settle();
			expect(
				el.querySelector('button.jump:not(.jump-fade-leave-active)'),
			).toBeNull();
			expect(scroller.scrollTop).toBe(bottom());
			app.unmount();
			el.remove();
		});
	});
});

describe('MessageBubble English voice control', () => {
	const MB = 94 * 1024 * 1024;
	const voiceBox = (el: HTMLElement) => el.querySelector<HTMLElement>('.voice');
	const voiceButtons = (el: HTMLElement) =>
		Array.from(el.querySelectorAll<HTMLButtonElement>('.voice button'));
	const buttonByText = (el: HTMLElement, text: string) =>
		voiceButtons(el).find((b) => b.textContent?.trim() === text);
	let refresh: jest.SpyInstance;

	beforeEach(() => {
		voicePack.supported = true;
		voicePack.installed = false;
		voicePack.installing = false;
		voicePack.progress = 0;
		voicePack.error = null;
		voicePack.sizeBytes = MB;
		voicePack.statusRequested = false;
		refresh = jest.spyOn(voicePack, 'refresh').mockResolvedValue();
	});

	afterEach(() => {
		refresh.mockRestore();
		voicePack.supported = false;
		voicePack.installed = false;
		voicePack.installing = false;
		voicePack.error = null;
	});

	const englishReply = (id: string) =>
		mountDom('MessageBubble', {
			message: msg({ id, body_md: 'Hello there.' }),
			html: renderBody('Hello there.'),
		});

	it('offers the download with its size and the on-device hint', () => {
		const mounted = englishReply('v1');
		const btn = buttonByText(mounted.el, 'Download English voice (94 MB)');
		expect(btn?.title).toBe('Speech is generated on this device');
		mounted.unmount();
	});

	it('starts the install when the download button is clicked', () => {
		const install = jest.spyOn(voicePack, 'install').mockResolvedValue();
		const mounted = englishReply('v2');
		buttonByText(mounted.el, 'Download English voice (94 MB)')!.click();
		expect(install).toHaveBeenCalledTimes(1);
		install.mockRestore();
		mounted.unmount();
	});

	it('shows the download percentage and cancels a running download', async () => {
		const cancel = jest.spyOn(voicePack, 'cancel').mockResolvedValue();
		voicePack.installing = true;
		voicePack.progress = 0.42;
		const mounted = englishReply('v3');
		expect(voiceBox(mounted.el)?.textContent).toContain('Downloading 42%');
		buttonByText(mounted.el, 'Cancel')!.click();
		expect(cancel).toHaveBeenCalledTimes(1);
		cancel.mockRestore();
		mounted.unmount();
	});

	it('shows a short error and offers the download again', async () => {
		const install = jest.spyOn(voicePack, 'install').mockResolvedValue();
		voicePack.error = 'disk full';
		const mounted = englishReply('v4');
		expect(voiceBox(mounted.el)?.textContent).toContain(
			'English voice download failed',
		);
		expect(voiceBox(mounted.el)?.textContent).not.toContain('disk full');
		buttonByText(mounted.el, 'Download English voice (94 MB)')!.click();
		expect(install).toHaveBeenCalledTimes(1);
		install.mockRestore();
		mounted.unmount();
	});

	it('shows no voice controls once the voice is installed', () => {
		voicePack.installed = true;
		const mounted = englishReply('v5');
		expect(voiceButtons(mounted.el)).toHaveLength(0);
		expect(mounted.el.textContent).not.toContain('Remove English voice');
		mounted.unmount();
	});

	it('is hidden for Russian replies, owner messages, decisions and unsupported platforms', () => {
		const ru = mountDom('MessageBubble', {
			message: msg({ id: 'r1', body_md: 'Привет.' }),
			html: renderBody('Привет.'),
		});
		expect(voiceBox(ru.el)).toBeNull();
		ru.unmount();

		const owner = mountDom('MessageBubble', {
			message: msg({
				id: 'r2',
				author: { kind: 'owner', id: 'me' },
				body_md: 'mine',
			}),
			html: renderBody('mine'),
		});
		expect(voiceBox(owner.el)).toBeNull();
		owner.unmount();

		const decision = mountDom('MessageBubble', {
			message: msg({ id: 'r3', kind: 'decision', body_md: 'Pick one' }),
		});
		expect(voiceBox(decision.el)).toBeNull();
		decision.unmount();

		voicePack.supported = false;
		const unsupported = englishReply('r4');
		expect(voiceBox(unsupported.el)).toBeNull();
		unsupported.unmount();
	});

	it('asks for the voice pack status once, not once per bubble', () => {
		const a = englishReply('s1');
		const b = englishReply('s2');
		const c = englishReply('s3');
		expect(refresh).toHaveBeenCalledTimes(1);
		a.unmount();
		b.unmount();
		c.unmount();
	});
});

describe('MessageBubble Russian voice control', () => {
	const MB = 61 * 1024 * 1024;
	const ru = voicePacks.ru;
	const box = (el: HTMLElement) => el.querySelector<HTMLElement>('.voice');
	const byText = (el: HTMLElement, text: string) =>
		Array.from(el.querySelectorAll<HTMLButtonElement>('.voice button')).find(
			(b) => b.textContent?.trim() === text,
		);
	const russianReply = (id: string) =>
		mountDom('MessageBubble', {
			message: msg({ id, body_md: 'Привет, как дела?' }),
			html: renderBody('Привет, как дела?'),
		});
	let refreshRu: jest.SpyInstance;
	let refreshEn: jest.SpyInstance;

	beforeEach(() => {
		ru.supported = true;
		ru.installed = false;
		ru.installing = false;
		ru.progress = 0;
		ru.error = null;
		ru.sizeBytes = MB;
		ru.statusRequested = false;
		voicePacks.en.statusRequested = false;
		refreshRu = jest.spyOn(ru, 'refresh').mockResolvedValue();
		refreshEn = jest.spyOn(voicePacks.en, 'refresh').mockResolvedValue();
	});

	afterEach(() => {
		refreshRu.mockRestore();
		refreshEn.mockRestore();
		ru.supported = false;
		ru.installed = false;
		ru.installing = false;
		ru.error = null;
	});

	it('offers the Russian download and installs only the Russian pack', () => {
		const install = jest.spyOn(ru, 'install').mockResolvedValue();
		const installEn = jest.spyOn(voicePacks.en, 'install').mockResolvedValue();
		const mounted = russianReply('ru1');
		expect(refreshRu).toHaveBeenCalledTimes(1);
		expect(refreshEn).not.toHaveBeenCalled();
		byText(mounted.el, 'Download Russian voice (61 MB)')!.click();
		expect(install).toHaveBeenCalledTimes(1);
		expect(installEn).not.toHaveBeenCalled();
		install.mockRestore();
		installEn.mockRestore();
		mounted.unmount();
	});

	it('shows Russian progress with cancel and no controls once installed', () => {
		const cancel = jest.spyOn(ru, 'cancel').mockResolvedValue();
		ru.installing = true;
		ru.progress = 0.5;
		const downloading = russianReply('ru2');
		expect(box(downloading.el)?.textContent).toContain('Downloading 50%');
		byText(downloading.el, 'Cancel')!.click();
		expect(cancel).toHaveBeenCalledTimes(1);
		cancel.mockRestore();
		downloading.unmount();

		ru.installing = false;
		ru.installed = true;
		const installed = russianReply('ru3');
		expect(box(installed.el)).toBeNull();
		installed.unmount();
	});

	it('shows a Russian download failure', () => {
		ru.error = 'disk full';
		const mounted = russianReply('ru4');
		expect(box(mounted.el)?.textContent).toContain(
			'Russian voice download failed',
		);
		mounted.unmount();
	});

	it('is hidden when the Russian pack is unsupported', () => {
		ru.supported = false;
		const mounted = russianReply('ru5');
		expect(box(mounted.el)).toBeNull();
		mounted.unmount();
	});
});

describe('MessageBubble external voice failure', () => {
	afterEach(() => {
		setEngine(speechSynthesisEngine);
		externalVoice.health = null;
	});

	it('shows the failure reason in the Speak button tooltip', async () => {
		externalVoice.health = {
			configured: true,
			mode: 'http',
			healthy: false,
			lastError: 'connection refused',
		};
		const fake: TtsEngine = {
			id: 'fake',
			isAvailable: () => true,
			speak: (_c, _l, hooks) => hooks.onError('external-error'),
			stop: jest.fn(),
		};
		setEngine(fake);
		const m = msg({ id: 'ext1', body_md: 'Hello there.' });
		const mounted = mountDom('MessageBubble', {
			message: m,
			html: renderBody(m.body_md),
		});
		speaker.toggle(m.id, m.body_md);
		await nextTick();
		expect(speaker.error).toBe('external-error');
		const btn = mounted.el.querySelector<HTMLButtonElement>('.macts button');
		expect(btn?.getAttribute('title')).toBe(
			'External voice failed: connection refused',
		);
		speaker.stop();
		mounted.unmount();
	});
});
