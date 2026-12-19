/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { TextEncoder } from 'node:util';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import {
	buildPopoutUrl,
	chatWindowLabel,
	parsePopoutParams,
} from '../chatWindow';
import { renderBody } from '../format';
import { createManagerStore, type ManagerApi } from '../store';
import { roomKey, type RoomInfo, type RoomRef } from '../types';

if (typeof globalThis.TextEncoder === 'undefined') {
	(globalThis as unknown as { TextEncoder: typeof TextEncoder }).TextEncoder =
		TextEncoder;
}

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
	if (id.startsWith('./')) return require(join(dir, id));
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

const makeRunnerApi = (): ManagerApi => ({
	rooms: jest.fn().mockResolvedValue([
		{
			room: { kind: 'manager', machine: 'mac' },
			title: 'Manager',
			local: true,
		},
	]),
	history: jest.fn().mockResolvedValue([]),
	send: jest.fn().mockResolvedValue(undefined),
	commands: jest.fn().mockResolvedValue([]),
	search: jest.fn().mockResolvedValue([]),
	queued: jest.fn().mockResolvedValue([]),
	cancel: jest.fn().mockResolvedValue(undefined),
	agentModels: jest.fn().mockResolvedValue([]),
	onMessage: jest.fn().mockResolvedValue(() => undefined),
	onActivity: jest.fn().mockResolvedValue(() => undefined),
	audit: jest.fn().mockResolvedValue([]),
	spawn: jest.fn().mockResolvedValue(undefined),
	switchAgent: jest.fn().mockResolvedValue(undefined),
	stop: jest.fn().mockResolvedValue(undefined),
	remove: jest.fn().mockResolvedValue(undefined),
});

describe('plugin rooms in Manager Chat store', () => {
	it('computes plugin:<pluginId>:<externalRoomId> keys and pop-out URLs', () => {
		const ref: RoomRef = {
			kind: 'plugin',
			machine: '',
			plugin_id: 'tmgr.tg-inbox',
			provider_id: 'telegram',
			external_room_id: 'chat-42',
		};
		const key = roomKey(ref);
		expect(key).toBe('plugin:tmgr.tg-inbox:chat-42');
		expect(chatWindowLabel(key)).toMatch(/^manager-chat-/);
		const url = buildPopoutUrl(key, 'http://localhost/manager.html');
		const parsed = parsePopoutParams(new URL(url).search);
		expect(parsed).toEqual({ roomKey: key, popout: true });
	});

	it('isolates plugin rooms from runner API, gates send on canSend, and blocks auto-send', async () => {
		const api = makeRunnerApi();
		const getHistory = jest.fn().mockResolvedValue({
			messages: [
				{
					id: 'pm1',
					roomId: 'c1',
					authorName: 'Alice',
					authorId: 'u1',
					tsMs: 1000,
					bodyMd: 'Hello from Telegram',
				},
			],
		});
		const sendMessage = jest.fn().mockResolvedValue({
			message: {
				id: 'pm2',
				roomId: 'c2',
				authorName: 'Owner',
				authorId: 'self',
				isSelf: true,
				tsMs: 2000,
				bodyMd: 'Confirmed!',
			},
		});
		api.pluginChat = { getHistory, sendMessage };
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });

		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'TG Inbox',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: false,
					rooms: [{ id: 'c1', title: 'ReadOnly Chat', unread: 2 }],
				},
				{
					pluginId: 'tmgr.rc-inbox',
					pluginName: 'RC Inbox',
					providerId: 'rocketchat',
					title: 'Rocket.Chat',
					canSend: true,
					rooms: [{ id: 'c2', title: 'Sendable Chat', unread: 1 }],
				},
			],
			actions: [],
		});

		const roKey = 'plugin:tmgr.tg-inbox:c1';
		const rwKey = 'plugin:tmgr.rc-inbox:c2';
		expect(store.unreadByRoom[roKey]).toBe(2);

		// Selecting a plugin room loads history via pluginBridge, never runner api.history
		(api.history as jest.Mock).mockClear();
		await store.select(roKey);
		expect(getHistory).toHaveBeenCalledWith('tmgr.tg-inbox', 'telegram', 'c1', {
			limit: 50,
		});
		expect(api.history).not.toHaveBeenCalled();
		expect(store.unreadByRoom[roKey]).toBe(0);
		expect(store.messagesByRoom[roKey]).toHaveLength(1);

		// Read-only room rejects send
		store.draft.text = 'Try sending';
		await store.send();
		expect(sendMessage).not.toHaveBeenCalled();
		expect(api.send).not.toHaveBeenCalled();
		expect(store.error).toContain('read-only');

		// Sendable room sends via pluginBridge, never runner api.send
		await store.select(rwKey);
		store.draft.text = 'Confirmed!';
		await store.send();
		expect(sendMessage).toHaveBeenCalledWith(
			'tmgr.rc-inbox',
			'rocketchat',
			'c2',
			{ text: 'Confirmed!' },
		);
		expect(api.send).not.toHaveBeenCalled();
		expect(store.draft.text).toBe('');

		// Voice / auto-send path sendTextToRoom is ALWAYS refused for plugin rooms
		expect(await store.sendTextToRoom(rwKey, 'Auto text')).toBe(false);
		expect(sendMessage).toHaveBeenCalledTimes(1);

		// Search finds loaded plugin messages without calling runner api.search when scoped
		store.openSearch(roKey);
		await store.runSearch('Telegram');
		expect(api.search).not.toHaveBeenCalled();
		expect(store.search.hits).toHaveLength(1);
		expect(store.search.hits[0].id).toBe('pm1');
	});

	it('auto-selects a pop-out lockedRoomKey once plugin snapshot arrives', async () => {
		const api = makeRunnerApi();
		const getHistory = jest.fn().mockResolvedValue({ messages: [] });
		api.pluginChat = { getHistory, sendMessage: jest.fn() };
		const store = createManagerStore(api);
		const targetKey = 'plugin:tmgr.tg-inbox:c99';
		await store.init({
			lockedRoomKey: targetKey,
			persistPlace: false,
		});
		expect(store.activeKey).toBeNull();

		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'TG Inbox',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: false,
					rooms: [{ id: 'c99', title: 'Popout Chat' }],
				},
			],
			actions: [],
		});
		await Promise.resolve();
		expect(store.activeKey).toBe(targetKey);
	});

	it('purges active removed plugin room on provider stop and ignores late pushed messages', async () => {
		const api = makeRunnerApi();
		const getHistory = jest.fn().mockResolvedValue({
			messages: [
				{
					id: 'pm1',
					roomId: 'c1',
					authorName: 'Alice',
					authorId: 'u1',
					tsMs: 1000,
					bodyMd: 'Active message',
				},
			],
		});
		api.pluginChat = { getHistory, sendMessage: jest.fn() };
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });

		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'TG Inbox',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: false,
					rooms: [{ id: 'c1', title: 'Chat 1' }],
				},
			],
			actions: [],
		});

		const k1 = 'plugin:tmgr.tg-inbox:c1';
		await store.select(k1);
		expect(store.activeKey).toBe(k1);
		expect(store.messagesByRoom[k1]).toHaveLength(1);

		// Plugin stops -> empty snapshot purges active room, cache, and falls back to manager room
		store.ingestPluginSnapshot({ providers: [], actions: [] });
		expect(store.messagesByRoom[k1]).toBeUndefined();
		expect(store.unreadByRoom[k1]).toBeUndefined();
		expect(store.activeKey).not.toBe(k1);

		// Late push for removed room is ignored and does not recreate cache
		store.ingestPluginMessages({
			pluginId: 'tmgr.tg-inbox',
			providerId: 'telegram',
			roomId: 'c1',
			messages: [
				{
					id: 'late1',
					roomId: 'c1',
					authorName: 'Alice',
					authorId: 'u1',
					tsMs: 2000,
					bodyMd: 'Late',
				},
			],
		});
		expect(store.messagesByRoom[k1]).toBeUndefined();
		expect(store.unreadByRoom[k1]).toBeUndefined();
	});
});

describe('ChatList plugin provider sections, pinning, collapsing & pop-out', () => {
	beforeEach(() => {
		localStorage.clear();
	});

	const pluginRoom = (
		id: string,
		title: string,
		providerId = 'telegram',
		providerTitle = 'Telegram',
	): RoomInfo => ({
		room: {
			kind: 'plugin',
			machine: '',
			plugin_id: `tmgr.${providerId}`,
			provider_id: providerId,
			external_room_id: id,
		},
		title,
		plugin_id: `tmgr.${providerId}`,
		provider_id: providerId,
		provider_title: providerTitle,
		read_only: true,
		can_send: false,
	});

	it('renders collapsible provider section with unread badge and supports pinning + pop-out', async () => {
		const openedInWindow: string[] = [];
		const r1 = pluginRoom('c1', 'Ops Alerts');
		const r2 = pluginRoom('c2', 'Design Sync');
		const k1 = roomKey(r1.room);
		const k2 = roomKey(r2.room);

		const mounted = mountDom('ChatList', {
			rooms: [
				{
					room: { kind: 'manager', machine: 'mac' },
					title: 'Manager',
					local: true,
				},
				r1,
				r2,
			],
			activeKey: 'manager:mac',
			unread: { [k1]: 3, [k2]: 2 },
			pinnedKeys: [k1],
			onOpenInWindow: (k: string) => openedInWindow.push(k),
		});

		await nextTick();
		// k1 is pinned, k2 is in Telegram (1) section
		const toggleBtn = mounted.el.querySelector(
			'button[data-act="toggle-plugin-provider"]',
		) as HTMLButtonElement;
		expect(toggleBtn).not.toBeNull();
		expect(toggleBtn.textContent).toContain('Telegram (1)');

		// Collapse provider section -> shows unread count (2) on header and hides row
		toggleBtn.click();
		await nextTick();
		expect(toggleBtn.getAttribute('aria-expanded')).toBe('false');
		expect(toggleBtn.textContent).toContain('2');

		// Expand again and Cmd/Ctrl+Click emits open-in-window
		toggleBtn.click();
		await nextTick();
		const rows = [...mounted.el.querySelectorAll('button.crow')];
		const designRow = rows.find((b) =>
			b.textContent?.includes('Design Sync'),
		) as HTMLButtonElement;
		expect(designRow).toBeDefined();
		const isMac = /mac|darwin/i.test(
			`${navigator.platform ?? ''} ${navigator.userAgent ?? ''}`,
		);
		designRow.dispatchEvent(
			new MouseEvent('click', {
				bubbles: true,
				button: 0,
				metaKey: isMac,
				ctrlKey: !isMac,
			}),
		);
		await nextTick();
		expect(openedInWindow).toEqual([k2]);
		mounted.unmount();
	});
});

describe('Composer read-only vs sendable state', () => {
	it('renders read-only notice when readOnly is true and active input when false', async () => {
		const ro = mountDom('Composer', {
			modelValue: '',
			readOnly: true,
			allowAttachments: false,
		});
		await nextTick();
		expect(ro.el.querySelector('.readonly-bar')).not.toBeNull();
		expect(ro.el.querySelector('textarea')).toBeNull();
		expect(ro.el.querySelector('button.go')).toBeNull();
		ro.unmount();

		const rw = mountDom('Composer', {
			modelValue: 'Hello',
			readOnly: false,
			allowAttachments: false,
		});
		await nextTick();
		expect(rw.el.querySelector('.readonly-bar')).toBeNull();
		expect(rw.el.querySelector('textarea')).not.toBeNull();
		expect(rw.el.querySelector('button.clip')).toBeNull();
		expect(
			(rw.el.querySelector('button.go') as HTMLButtonElement).disabled,
		).toBe(false);
		rw.unmount();
	});
});

describe('XSS-safe rendering of plugin message body_md', () => {
	it('strips script tags, inline event handlers, and javascript: links', () => {
		const html = renderBody(
			'Hello <script>alert(1)</script><img src=x onerror=alert(2)> [click](javascript:alert(3)) **bold**',
		);
		expect(html).not.toContain('<script');
		expect(html).not.toContain('<img');
		expect(html).not.toContain('javascript:');
		expect(html).toContain('<strong>bold</strong>');
	});
});
