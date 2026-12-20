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
	focusComposerIfAllowed,
	shouldAutoFocusComposer,
} from '../composerFocus';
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
	const state = reactive(props);
	const app = createApp({ render: () => h(load(name), state) }).use(i18n);
	app.mount(el);
	return {
		el,
		state,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const mgrRoom: RoomRef = { kind: 'manager', machine: 'mac' };
const sessA: RoomRef = { kind: 'session', machine: 'mac', session: 'sess-a' };
const sessB: RoomRef = { kind: 'session', machine: 'mac', session: 'sess-b' };
const pluginRoom: RoomRef = {
	kind: 'plugin',
	machine: 'mac',
	plugin_id: 'tg',
	external_room_id: 'chat-42',
};

const makeRooms = (): RoomInfo[] => [
	{ room: mgrRoom, title: 'Manager', local: true, manager_running: true },
	{
		room: sessA,
		title: 'Alpha Task',
		agent: 'claude',
		state: 'idle',
		local: true,
		can_rename: true,
	},
	{
		room: sessB,
		title: 'Beta Task',
		agent: 'codex',
		state: 'working',
		local: true,
		can_interrupt: true,
		can_stop: true,
		can_rename: true,
	},
	{
		room: pluginRoom,
		title: 'Telegram Ops',
		plugin_id: 'tg',
		provider_id: 'telegram',
		provider_title: 'Telegram',
		subtitle: '@ops',
	},
];

describe('ChatList quick Pin/Unpin button', () => {
	beforeEach(() => {
		localStorage.clear();
		document.body.innerHTML = '';
	});

	afterEach(() => {
		document.body.innerHTML = '';
	});

	it('renders quick pin button immediately to the left of ... for session and plugin rows, not manager', () => {
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		for (const ref of [sessA, sessB, pluginRoom]) {
			const key = roomKey(ref);
			const moreBtn = el.querySelector<HTMLButtonElement>(
				`button[data-act="row-more-actions"][data-room-key="${key}"]`,
			);
			const pinBtn = el.querySelector<HTMLButtonElement>(
				`button[data-act="row-toggle-pin"][data-room-key="${key}"]`,
			);
			expect(moreBtn).not.toBeNull();
			expect(pinBtn).not.toBeNull();
			expect(moreBtn!.previousElementSibling).toBe(pinBtn);
			expect(pinBtn!.getAttribute('title')).toBe('Pin');
			expect(pinBtn!.getAttribute('aria-pressed')).toBe('false');
			expect(pinBtn!.classList.contains('active')).toBe(false);
		}

		expect(
			el.querySelector(
				`button[data-act="row-toggle-pin"][data-room-key="${roomKey(mgrRoom)}"]`,
			),
		).toBeNull();

		unmount();
	});

	it('toggles pin state on a session row without switching active room and updates active/tooltip state', async () => {
		const onSelect = jest.fn();
		const onTogglePin = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onSelect,
			onTogglePin,
		});

		const keyB = roomKey(sessB);
		const pinBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyB}"]`,
		)!;
		pinBtn.click();
		await nextTick();

		expect(onSelect).not.toHaveBeenCalled();
		expect(onTogglePin).toHaveBeenCalledWith(keyB);

		const pinnedBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyB}"]`,
		)!;
		expect(pinnedBtn.classList.contains('active')).toBe(true);
		expect(pinnedBtn.getAttribute('title')).toBe('Unpin');
		expect(pinnedBtn.getAttribute('aria-pressed')).toBe('true');

		pinnedBtn.click();
		await nextTick();

		expect(onSelect).not.toHaveBeenCalled();
		expect(onTogglePin).toHaveBeenCalledTimes(2);

		const unpinnedBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyB}"]`,
		)!;
		expect(unpinnedBtn.classList.contains('active')).toBe(false);
		expect(unpinnedBtn.getAttribute('title')).toBe('Pin');
		expect(unpinnedBtn.getAttribute('aria-pressed')).toBe('false');

		unmount();
	});

	it('toggles pin state on a plugin chat row without switching active room', async () => {
		const onSelect = jest.fn();
		const onTogglePin = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onSelect,
			onTogglePin,
		});

		const keyP = roomKey(pluginRoom);
		el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyP}"]`,
		)!.click();
		await nextTick();

		expect(onSelect).not.toHaveBeenCalled();
		expect(onTogglePin).toHaveBeenCalledWith(keyP);

		const pinnedBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyP}"]`,
		)!;
		expect(pinnedBtn.classList.contains('active')).toBe(true);
		expect(pinnedBtn.getAttribute('title')).toBe('Unpin');

		pinnedBtn.click();
		await nextTick();

		expect(onSelect).not.toHaveBeenCalled();
		const unpinnedBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyP}"]`,
		)!;
		expect(unpinnedBtn.classList.contains('active')).toBe(false);
		expect(unpinnedBtn.getAttribute('title')).toBe('Pin');

		unmount();
	});

	it('hides the static pin indicator when hover/focus-within/menu-open reveals the quick-pin button so only one pin icon is shown', () => {
		const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');
		expect(css).toMatch(
			/\.manager \.crow-item:hover \.crow-pin,[\s\S]*?\.manager \.crow-item:focus-within \.crow-pin,[\s\S]*?\.manager \.crow-item\.menu-open \.crow-pin\s*\{\s*opacity:\s*0;/,
		);

		const keyB = roomKey(sessB);
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			pinnedKeys: [keyB],
		});

		const pinBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-toggle-pin"][data-room-key="${keyB}"]`,
		);
		expect(pinBtn).not.toBeNull();
		const rowItem = pinBtn!.closest('.crow-item')!;
		expect(rowItem.querySelectorAll('.crow-pin')).toHaveLength(1);
		expect(rowItem.querySelectorAll('.crow-pin-btn')).toHaveLength(1);

		unmount();
	});
});

describe('ChatList right-click context menu', () => {
	const origW = window.innerWidth;
	const origH = window.innerHeight;

	beforeEach(() => {
		localStorage.clear();
		document.body.innerHTML = '';
		Object.defineProperty(window, 'innerWidth', {
			configurable: true,
			value: 1024,
		});
		Object.defineProperty(window, 'innerHeight', {
			configurable: true,
			value: 768,
		});
	});

	afterEach(() => {
		document.body.innerHTML = '';
		Object.defineProperty(window, 'innerWidth', {
			configurable: true,
			value: origW,
		});
		Object.defineProperty(window, 'innerHeight', {
			configurable: true,
			value: origH,
		});
	});

	it('prevents default and opens popover at pointer coordinates without selecting the row', async () => {
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onSelect,
		});

		const betaRow = Array.from(el.querySelectorAll('button.crow')).find((b) =>
			b.textContent?.includes('Beta Task'),
		)!;
		const ev = new MouseEvent('contextmenu', {
			bubbles: true,
			cancelable: true,
			clientX: 140,
			clientY: 210,
		});
		betaRow.dispatchEvent(ev);
		await nextTick();
		await nextTick();

		expect(ev.defaultPrevented).toBe(true);
		expect(onSelect).not.toHaveBeenCalled();

		const pop = document.body.querySelector<HTMLElement>(
			'.mgr-pop-portal .mh2-popover',
		);
		expect(pop).not.toBeNull();
		expect(pop!.querySelector('.mh2-pop-title')?.textContent).toContain(
			'Beta Task',
		);
		expect(pop!.style.left).toBe('140px');
		expect(pop!.style.top).toBe('210px');
		expect(pop!.querySelector('[data-act="toggle-pin"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="rename"]')).not.toBeNull();

		unmount();
	});

	it('clamps context menu position within viewport bounds near bottom/right edge', async () => {
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		const betaRow = Array.from(el.querySelectorAll('button.crow')).find((b) =>
			b.textContent?.includes('Beta Task'),
		)!;
		betaRow.dispatchEvent(
			new MouseEvent('contextmenu', {
				bubbles: true,
				cancelable: true,
				clientX: 990,
				clientY: 740,
			}),
		);
		await nextTick();
		await nextTick();

		const pop = document.body.querySelector<HTMLElement>(
			'.mgr-pop-portal .mh2-popover',
		)!;
		const left = parseInt(pop.style.left, 10);
		const top = parseInt(pop.style.top, 10);
		// Fallback popover dimensions in jsdom are 316x380 with 12px margin
		expect(left).toBe(1024 - 316 - 12);
		expect(top).toBe(768 - 380 - 12);

		unmount();
	});

	it('opens context menu for plugin rows and closes on Escape and outside pointerdown', async () => {
		const onSelect = jest.fn();
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
			onSelect,
		});

		const pluginRow = Array.from(el.querySelectorAll('button.crow')).find((b) =>
			b.textContent?.includes('Telegram Ops'),
		)!;
		const ev = new MouseEvent('contextmenu', {
			bubbles: true,
			cancelable: true,
			clientX: 120,
			clientY: 160,
		});
		pluginRow.dispatchEvent(ev);
		await nextTick();

		expect(ev.defaultPrevented).toBe(true);
		expect(onSelect).not.toHaveBeenCalled();

		const pop = document.body.querySelector<HTMLElement>(
			'.mgr-pop-portal .mh2-popover',
		);
		expect(pop).not.toBeNull();
		expect(pop!.querySelector('.mh2-pop-title')?.textContent).toContain(
			'Telegram Ops',
		);
		expect(pop!.querySelector('[data-act="toggle-pin"]')).not.toBeNull();
		expect(pop!.querySelector('[data-act="rename"]')).toBeNull();

		document.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
		);
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).toBeNull();

		// Reopen and close via outside pointerdown
		pluginRow.dispatchEvent(
			new MouseEvent('contextmenu', {
				bubbles: true,
				cancelable: true,
				clientX: 120,
				clientY: 160,
			}),
		);
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).not.toBeNull();

		document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).toBeNull();

		unmount();
	});

	it('works alongside clicking ... button anchored to the button', async () => {
		const { el, unmount } = mountDom('ChatList', {
			rooms: makeRooms(),
			activeKey: roomKey(sessA),
		});

		const moreBtn = el.querySelector<HTMLButtonElement>(
			`button[data-act="row-more-actions"][data-room-key="${roomKey(sessB)}"]`,
		)!;
		jest.spyOn(moreBtn, 'getBoundingClientRect').mockReturnValue({
			top: 100,
			left: 200,
			right: 224,
			bottom: 124,
			width: 24,
			height: 24,
			x: 200,
			y: 100,
			toJSON: () => ({}),
		});

		moreBtn.click();
		await nextTick();
		await nextTick();

		const pop = document.body.querySelector<HTMLElement>(
			'.mgr-pop-portal .mh2-popover',
		)!;
		expect(pop.style.left).toBe('230px');
		expect(pop.style.top).toBe('100px');

		// Clicking ... again toggles it closed
		moreBtn.click();
		await nextTick();
		await nextTick();
		expect(document.body.querySelector('.mgr-pop-portal')).toBeNull();

		unmount();
	});
});

describe('ChatHeader double-click title inline rename', () => {
	afterEach(() => {
		document.body.innerHTML = '';
	});

	const renameableSession: RoomInfo = {
		room: sessA,
		title: 'Alpha Task',
		agent: 'claude',
		state: 'idle',
		local: true,
		can_rename: true,
	};

	const secondSession: RoomInfo = {
		room: sessB,
		title: 'Beta Task',
		agent: 'codex',
		state: 'idle',
		local: true,
		can_rename: true,
	};

	it('double-clicks renameable title to edit, focuses & selects input, and submits on Enter without double-submit on blur', async () => {
		const onRename = jest.fn();
		const { el, unmount } = mountDom('ChatHeader', {
			info: renameableSession,
			onRename,
		});

		const titleEl = el.querySelector<HTMLElement>('.mh2 .t > b')!;
		expect(titleEl.classList.contains('renameable')).toBe(true);
		expect(titleEl.hasAttribute('data-tauri-drag-region')).toBe(false);
		titleEl.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
		await nextTick();

		const input = el.querySelector<HTMLInputElement>(
			'.mh2 .t input.rename-input',
		);
		expect(input).not.toBeNull();
		expect(input!.value).toBe('Alpha Task');
		expect(document.activeElement).toBe(input);
		expect(input!.selectionStart).toBe(0);
		expect(input!.selectionEnd).toBe('Alpha Task'.length);

		input!.value = '  Renamed Alpha  ';
		input!.dispatchEvent(new Event('input'));
		input!.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
		);
		input!.dispatchEvent(new FocusEvent('blur'));
		await nextTick();

		expect(onRename).toHaveBeenCalledTimes(1);
		expect(onRename).toHaveBeenCalledWith('Renamed Alpha');
		expect(el.querySelector('input.rename-input')).toBeNull();

		unmount();
	});

	it('cancels on Escape without saving even if blur follows', async () => {
		const onRename = jest.fn();
		const { el, unmount } = mountDom('ChatHeader', {
			info: renameableSession,
			onRename,
		});

		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();

		const input = el.querySelector<HTMLInputElement>('input.rename-input')!;
		input.value = 'Should Not Save';
		input.dispatchEvent(new Event('input'));
		input.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
		);
		input.dispatchEvent(new FocusEvent('blur'));
		await nextTick();

		expect(onRename).not.toHaveBeenCalled();
		expect(el.querySelector('input.rename-input')).toBeNull();

		unmount();
	});

	it('commits on blur when changed and non-empty, ignores unchanged or blank', async () => {
		const onRename = jest.fn();
		const { el, unmount } = mountDom('ChatHeader', {
			info: renameableSession,
			onRename,
		});

		// Blank draft -> cancel without emitting
		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();
		let input = el.querySelector<HTMLInputElement>('input.rename-input')!;
		input.value = '   ';
		input.dispatchEvent(new Event('input'));
		input.dispatchEvent(new FocusEvent('blur'));
		await nextTick();
		expect(onRename).not.toHaveBeenCalled();

		// Unchanged draft -> cancel without emitting
		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();
		input = el.querySelector<HTMLInputElement>('input.rename-input')!;
		input.dispatchEvent(new FocusEvent('blur'));
		await nextTick();
		expect(onRename).not.toHaveBeenCalled();

		// Changed draft -> commits trimmed title
		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();
		input = el.querySelector<HTMLInputElement>('input.rename-input')!;
		input.value = '  Blur Saved  ';
		input.dispatchEvent(new Event('input'));
		input.dispatchEvent(new FocusEvent('blur'));
		await nextTick();
		expect(onRename).toHaveBeenCalledTimes(1);
		expect(onRename).toHaveBeenCalledWith('Blur Saved');

		unmount();
	});

	it('cancels editing automatically when switching rooms', async () => {
		const onRename = jest.fn();
		const { el, state, unmount } = mountDom('ChatHeader', {
			info: renameableSession,
			onRename,
		});

		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();
		expect(el.querySelector('input.rename-input')).not.toBeNull();

		state.info = secondSession;
		await nextTick();

		expect(el.querySelector('input.rename-input')).toBeNull();
		expect(onRename).not.toHaveBeenCalled();

		unmount();
	});

	it('ignores double-click on non-renameable rooms (plugin, manager, non-local without can_rename) and when busy', async () => {
		const nonRenameable: RoomInfo[] = [
			{
				room: pluginRoom,
				title: 'Telegram Ops',
				plugin_id: 'tg',
				provider_id: 'telegram',
			},
			{ room: mgrRoom, title: 'Manager', local: true },
			{
				room: sessB,
				title: 'Remote ReadOnly',
				agent: 'codex',
				local: false,
				can_rename: false,
			},
		];

		for (const info of nonRenameable) {
			const { el, unmount } = mountDom('ChatHeader', { info });
			const titleEl = el.querySelector<HTMLElement>('.mh2 .t > b')!;
			expect(titleEl.classList.contains('renameable')).toBe(false);
			titleEl.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
			await nextTick();
			expect(el.querySelector('input.rename-input')).toBeNull();
			unmount();
		}

		const busyHeader = mountDom('ChatHeader', {
			info: renameableSession,
			busy: true,
		});
		busyHeader.el
			.querySelector<HTMLElement>('.mh2 .t > b')!
			.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
		await nextTick();
		expect(busyHeader.el.querySelector('input.rename-input')).toBeNull();
		busyHeader.unmount();
	});

	it('is not stolen by composer auto-focus while header rename input is focused', async () => {
		const { el, unmount } = mountDom('ChatHeader', {
			info: renameableSession,
		});

		const composer = document.createElement('textarea');
		document.body.appendChild(composer);

		el.querySelector<HTMLElement>('.mh2 .t > b')!.dispatchEvent(
			new MouseEvent('dblclick', { bubbles: true }),
		);
		await nextTick();

		const input = el.querySelector<HTMLInputElement>('input.rename-input')!;
		expect(document.activeElement).toBe(input);

		const guardState = {
			hasActiveRoom: true,
			ptyActive: false,
			searchOpen: false,
			readOnly: false,
			hasBlockingOverlay: false,
		};
		expect(shouldAutoFocusComposer(guardState, composer)).toBe(false);
		expect(focusComposerIfAllowed(guardState, composer)).toBe(false);
		expect(document.activeElement).toBe(input);

		composer.remove();
		unmount();
	});
});
