/**
 * @jest-environment jsdom
 */
import type { ManagerChatActionSnapshot } from '@/pluginSystem/host';
import {
	createManagerChatRelayClient,
	createManagerChatRelayHost,
	MANAGER_CHAT_CALL,
	MANAGER_CHAT_RESULT,
} from '@/pluginSystem/managerChatRelay';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { Marked, type Token } from 'marked';
import { TextEncoder } from 'node:util';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import {
	agentTargetRooms,
	buildPluginTaskPrefill,
	defaultDraftTargetRoom,
	formatPluginDraftWithAiPrompt,
	formatPluginSendToAgentDraft,
	mergeStagedDraftText,
	pluginActionKey,
	pluginActionsForMessage,
	sanitizePluginText,
	toPluginActionMessage,
} from '../pluginBridge';
import { createManagerStore, type ManagerApi } from '../store';
import {
	roomKey,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
} from '../types';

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
	if (id.startsWith('../')) return require(join(dir, id));
	if (id.startsWith('@/'))
		return require(join(__dirname, '..', '..', id.slice(2)));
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

const pluginRoomRef: RoomRef = {
	kind: 'plugin',
	machine: '',
	plugin_id: 'tmgr.tg-inbox',
	provider_id: 'telegram',
	external_room_id: 'chat-42',
};

const pluginRoomInfo: RoomInfo = {
	room: pluginRoomRef,
	title: 'Alice',
	subtitle: '@alice',
	plugin_id: 'tmgr.tg-inbox',
	provider_id: 'telegram',
	provider_title: 'Telegram',
	can_send: true,
	read_only: false,
	external_url: 'https://t.me/alice/99',
};

const pluginMsg: ChatMessage = {
	v: 1,
	id: 'm-101',
	room: pluginRoomRef,
	author: { kind: 'plugin', id: 'u-alice', name: 'Alice' },
	ts_ms: 1700000000000,
	kind: 'text',
	body_md: 'Can we move the release to Friday?\nNeed QA sign-off first.',
};

const managerRoomRef: RoomRef = { kind: 'manager', machine: 'mac' };
const managerMsg: ChatMessage = {
	v: 1,
	id: 'm-mgr-1',
	room: managerRoomRef,
	author: { kind: 'manager', id: 'mgr', name: 'Manager' },
	ts_ms: 1700000001000,
	kind: 'text',
	body_md: 'All checks passed.',
};

const makeRunnerApi = (rooms?: RoomInfo[]): ManagerApi => ({
	rooms: jest.fn().mockResolvedValue(
		rooms ?? [
			{
				room: { kind: 'manager', machine: 'mac' },
				title: 'Manager',
				local: true,
			},
			{
				room: { kind: 'session', machine: 'mac', session: 's_1234567890' },
				title: 'Frontend Agent',
				agent: 'claude',
				local: true,
			},
		],
	),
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

describe('pluginBridge helpers', () => {
	it('formats a Draft with AI prompt with provider, room, author, and quoted excerpt', () => {
		const prompt = formatPluginDraftWithAiPrompt(pluginMsg, pluginRoomInfo);
		expect(prompt).toContain('Telegram (Alice)');
		expect(prompt).toContain('by Alice');
		expect(prompt).toContain('> Can we move the release to Friday?');
		expect(prompt).toContain('> Need QA sign-off first.');
		expect(prompt).toContain('review and send it myself');
	});

	it('formats a Send to Agent draft with quoted text and safe external URL only', () => {
		const safeDraft = formatPluginSendToAgentDraft(pluginMsg, pluginRoomInfo);
		expect(safeDraft).toContain('From Telegram · Alice (Alice):');
		expect(safeDraft).toContain('> Can we move the release to Friday?');
		expect(safeDraft).toContain('Source: https://t.me/alice/99');

		const unsafeDraft = formatPluginSendToAgentDraft(pluginMsg, {
			...pluginRoomInfo,
			external_url: 'javascript:alert(1)',
		});
		expect(unsafeDraft).not.toContain('javascript:');
	});

	it('builds Create Task prefill with title, body, and source metadata', () => {
		const prefill = buildPluginTaskPrefill(pluginMsg, pluginRoomInfo);
		expect(prefill.title).toBe('Can we move the release to Friday?');
		expect(prefill.description).toContain('Need QA sign-off first.');
		expect(prefill.description).toContain('Source: Telegram · Alice (Alice)');
		expect(prefill.description).toContain('https://t.me/alice/99');

		const emptyPrefill = buildPluginTaskPrefill(
			{ ...pluginMsg, body_md: '   ' },
			pluginRoomInfo,
		);
		expect(emptyPrefill.title).toBe('[Telegram] Alice');
	});

	it('sanitizes unsafe markdown link schemes, nested brackets, reference links, HTML, and metadata recombination', () => {
		const malicious: ChatMessage = {
			...pluginMsg,
			body_md:
				'Check [bad](javascript:alert(1)), [[nested]](javascript:alert(2)), and [also](<data:text/html,x>) <script>alert(1)</script> plus [ok](https://example.com/a)',
		};
		const sanitized = sanitizePluginText(malicious.body_md);
		expect(sanitized).not.toContain('javascript:');
		expect(sanitized).not.toContain('data:text/html');
		expect(sanitized).not.toContain('<script>');
		expect(sanitized).toContain('bad');
		expect(sanitized).toContain('nested');
		expect(sanitized).toContain('[ok](<https://example.com/a>)');

		expect(
			formatPluginDraftWithAiPrompt(malicious, pluginRoomInfo),
		).not.toContain('javascript:');
		expect(
			formatPluginSendToAgentDraft(malicious, pluginRoomInfo),
		).not.toContain('<script>');
		const prefill = buildPluginTaskPrefill(malicious, pluginRoomInfo);
		expect(prefill.title).not.toContain('javascript:');
		expect(prefill.description).not.toContain('javascript:');
		expect(prefill.description).toContain('[ok](<https://example.com/a>)');

		const refLinkMsg: ChatMessage = {
			...pluginMsg,
			author: {
				kind: 'plugin',
				id: 'u-1',
				name: '<b>Eve</b> [x](javascript:alert(2))',
			},
			body_md:
				'See [open][x] and [good][ok]\n\n[x]: javascript:alert(1)\n[ok]: https://example.com/safe',
		};
		const dirtyRoom: RoomInfo = {
			...pluginRoomInfo,
			provider_title: '[click',
			title: '](javascript:alert(1)) <img src=x onerror=alert(1)>',
			external_url: 'https://safe.example/\n\n[click](javascript:alert(1))',
		};
		const prompt = formatPluginDraftWithAiPrompt(refLinkMsg, dirtyRoom);
		expect(prompt).not.toMatch(/\]\s*\(\s*javascript:/i);
		expect(prompt).not.toContain('alert(1)');
		expect(prompt).not.toContain('<img');
		expect(prompt).not.toContain('<b>');
		expect(prompt).toContain('[good](<https://example.com/safe>)');

		const agentDraft = formatPluginSendToAgentDraft(refLinkMsg, dirtyRoom);
		expect(agentDraft).not.toMatch(/\]\s*\(\s*javascript:/i);
		expect(agentDraft).not.toContain('Source:');

		const reactivationPayloads = [
			'`[click](javascript:alert(1))`',
			'\\[click\\]\\(javascript:alert(1)\\)',
			'[a](<https://example.com/a)[click](javascript:alert(1))>)',
			'```\n[code](javascript:alert(1))\n```',
			'alice@example.com',
			'<alice@example.com>',
			'ftp://attacker.example/file',
		];
		const collectLinkHrefs = (tokens: readonly Token[]): string[] => {
			const hrefs: string[] = [];
			for (const tok of tokens) {
				if (
					tok.type === 'link' &&
					'href' in tok &&
					typeof tok.href === 'string'
				) {
					hrefs.push(tok.href);
				}
				if ('tokens' in tok && Array.isArray(tok.tokens)) {
					hrefs.push(...collectLinkHrefs(tok.tokens as Token[]));
				}
			}
			return hrefs;
		};
		const md = new Marked({ gfm: true, breaks: true, async: false });
		for (const payload of reactivationPayloads) {
			const out = sanitizePluginText(payload);
			const hrefs = collectLinkHrefs(md.lexer(out));
			for (const href of hrefs) {
				expect(href).toMatch(/^https?:\/\//i);
			}
		}
	});

	it('filters custom plugin actions by scope and pluginId', () => {
		const actions: ManagerChatActionSnapshot[] = [
			{
				pluginId: 'tmgr.tg-inbox',
				pluginName: 'TG',
				id: 'tmgr.tg-inbox.summarize',
				title: 'Summarize thread',
				scope: 'provider',
			},
			{
				pluginId: 'tmgr.slack-inbox',
				pluginName: 'Slack',
				id: 'tmgr.slack-inbox.pin',
				title: 'Pin in Slack',
				scope: 'provider',
			},
			{
				pluginId: 'tmgr.notes',
				pluginName: 'Notes',
				id: 'tmgr.notes.save',
				title: 'Save note',
				scope: 'all',
			},
		];

		expect(
			pluginActionsForMessage(actions, pluginMsg).map((a) => a.id),
		).toEqual(['tmgr.tg-inbox.summarize', 'tmgr.notes.save']);

		expect(
			pluginActionsForMessage(actions, managerMsg).map((a) => a.id),
		).toEqual(['tmgr.notes.save']);

		expect(
			pluginActionsForMessage(actions, {
				...pluginMsg,
				author: { kind: 'system', id: 'sys' },
				kind: 'system',
			}),
		).toEqual([]);
	});

	it('orders agent target rooms with local manager first and excludes plugin rooms', () => {
		const rooms: RoomInfo[] = [
			pluginRoomInfo,
			{
				room: { kind: 'session', machine: 'mac', session: 's_1' },
				title: 'Session 1',
				local: true,
			},
			{
				room: { kind: 'manager', machine: 'remote' },
				title: 'Remote Manager',
				local: false,
			},
			{
				room: { kind: 'manager', machine: 'mac' },
				title: 'Local Manager',
				local: true,
			},
		];
		const targets = agentTargetRooms(rooms);
		expect(targets.map((r) => r.title)).toEqual([
			'Local Manager',
			'Remote Manager',
			'Session 1',
		]);
		expect(defaultDraftTargetRoom(rooms)?.title).toBe('Local Manager');
	});

	it('merges staged draft text cleanly without losing existing input', () => {
		expect(mergeStagedDraftText('', 'Hello')).toBe('Hello');
		expect(mergeStagedDraftText('Existing', 'Addition')).toBe(
			'Existing\n\nAddition',
		);
		expect(mergeStagedDraftText('Existing\n', 'Addition')).toBe(
			'Existing\nAddition',
		);
	});

	it('converts ChatMessage back to ManagerChatMessageSpec for plugin actions', () => {
		expect(toPluginActionMessage(pluginMsg)).toEqual({
			id: 'm-101',
			roomId: 'chat-42',
			authorName: 'Alice',
			authorId: 'u-alice',
			isSelf: false,
			tsMs: 1700000000000,
			bodyMd: 'Can we move the release to Friday?\nNeed QA sign-off first.',
		});
	});
});

describe('manager store plugin bridge actions (strictly no auto-send)', () => {
	it('stages Draft with AI and Send to Agent into target agent composer without ever calling send', async () => {
		const sendMessage = jest.fn();
		const runAction = jest.fn().mockResolvedValue(undefined);
		const api = makeRunnerApi();
		api.pluginChat = {
			getHistory: jest.fn().mockResolvedValue({ messages: [] }),
			sendMessage,
			runAction,
		};
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });
		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'Telegram',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: true,
					rooms: [{ id: 'chat-42', title: 'Alice' }],
				},
			],
			actions: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'Telegram',
					id: 'tmgr.tg-inbox.summarize',
					title: 'Summarize',
					scope: 'provider',
				},
			],
		});

		const pKey = roomKey(pluginRoomRef);
		await store.select(pKey);
		expect(store.activeKey).toBe(pKey);

		const managerKey = roomKey({ kind: 'manager', machine: 'mac' });
		const prompt = formatPluginDraftWithAiPrompt(pluginMsg, pluginRoomInfo);
		const ok = await store.stageDraftInRoom(managerKey, prompt);
		expect(ok).toBe(true);
		expect(store.activeKey).toBe(managerKey);
		expect(store.draft.text).toBe(prompt);
		expect(api.send).not.toHaveBeenCalled();
		expect(sendMessage).not.toHaveBeenCalled();

		const sessionKey = roomKey({
			kind: 'session',
			machine: 'mac',
			session: 's_1234567890',
		});
		const quoted = formatPluginSendToAgentDraft(pluginMsg, pluginRoomInfo);
		const okSession = await store.stageDraftInRoom(sessionKey, quoted);
		expect(okSession).toBe(true);
		expect(store.activeKey).toBe(sessionKey);
		expect(store.draft.text).toBe(quoted);
		expect(api.send).not.toHaveBeenCalled();
		expect(sendMessage).not.toHaveBeenCalled();
	});

	it('refuses to stage an AI/agent bridge draft into an external plugin room', async () => {
		const sendMessage = jest.fn();
		const api = makeRunnerApi();
		api.pluginChat = {
			getHistory: jest.fn().mockResolvedValue({ messages: [] }),
			sendMessage,
		};
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });
		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'Telegram',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: true,
					rooms: [{ id: 'chat-42', title: 'Alice' }],
				},
			],
			actions: [],
		});

		const pKey = roomKey(pluginRoomRef);
		const ok = await store.stageDraftInRoom(pKey, 'Should never stage here');
		expect(ok).toBe(false);
		expect(sendMessage).not.toHaveBeenCalled();
		expect(api.send).not.toHaveBeenCalled();
	});

	it('executes registered custom plugin actions via relay runAction and blocks unregistered or cross-plugin actions', async () => {
		const hostSendMessage = jest.fn();
		const hostRunAction = jest.fn().mockResolvedValue(undefined);
		const action: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.tg-inbox',
			pluginName: 'Telegram',
			id: 'tmgr.tg-inbox.mark-read',
			title: 'Mark read',
			scope: 'provider',
		};
		const otherAction: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.slack-inbox',
			pluginName: 'Slack',
			id: 'tmgr.slack-inbox.pin',
			title: 'Pin in Slack',
			scope: 'provider',
		};
		const token = 'relay-test-token';
		let client!: ReturnType<typeof createManagerChatRelayClient>;
		const host = createManagerChatRelayHost({
			token,
			send: (_target, channel, payload) => {
				if (channel === MANAGER_CHAT_RESULT) client.onResult(payload);
			},
			getSnapshot: () => ({ providers: [], actions: [action, otherAction] }),
			getHistory: jest.fn().mockResolvedValue({ messages: [] }),
			sendMessage: hostSendMessage,
			refreshRooms: jest.fn().mockResolvedValue([]),
			runAction: hostRunAction,
		});
		client = createManagerChatRelayClient({
			label: 'manager',
			getToken: () => token,
			send: (_target, channel, payload) => {
				if (channel === MANAGER_CHAT_CALL) void host.onCall(payload);
			},
		});

		const api = makeRunnerApi();
		api.pluginChat = client;
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });
		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'Telegram',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: true,
					rooms: [{ id: 'chat-42', title: 'Alice' }],
				},
			],
			actions: [action, otherAction],
		});

		await store.runPluginMessageAction(otherAction, pluginMsg);
		expect(hostRunAction).not.toHaveBeenCalled();

		await store.runPluginMessageAction(action, pluginMsg);
		expect(hostRunAction).toHaveBeenCalledWith(
			'tmgr.tg-inbox',
			'tmgr.tg-inbox.mark-read',
			{
				roomKey: roomKey(pluginRoomRef),
				pluginId: 'tmgr.tg-inbox',
				roomId: 'chat-42',
				message: toPluginActionMessage(pluginMsg),
			},
		);
		expect(Object.keys(store.pluginActionBusy)).toEqual([]);
		expect(store.error).toBeNull();
		expect(hostSendMessage).not.toHaveBeenCalled();
		expect(api.send).not.toHaveBeenCalled();
	});

	it('tracks concurrent plugin actions independently and rejects duplicate in-flight invocations', async () => {
		let resolveA!: () => void;
		let resolveB!: () => void;
		const runAction = jest.fn().mockImplementation((_p: string, id: string) => {
			if (id === 'tmgr.tg-inbox.a') {
				return new Promise<void>((r) => {
					resolveA = r;
				});
			}
			return new Promise<void>((r) => {
				resolveB = r;
			});
		});
		const actionA: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.tg-inbox',
			pluginName: 'Telegram',
			id: 'tmgr.tg-inbox.a',
			title: 'Action A',
			scope: 'provider',
		};
		const actionB: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.tg-inbox',
			pluginName: 'Telegram',
			id: 'tmgr.tg-inbox.b',
			title: 'Action B',
			scope: 'provider',
		};
		const api = makeRunnerApi();
		api.pluginChat = {
			getHistory: jest.fn().mockResolvedValue({ messages: [] }),
			sendMessage: jest.fn(),
			runAction,
		};
		const store = createManagerStore(api);
		await store.init({ persistPlace: false });
		store.ingestPluginSnapshot({
			providers: [
				{
					pluginId: 'tmgr.tg-inbox',
					pluginName: 'Telegram',
					providerId: 'telegram',
					title: 'Telegram',
					canSend: true,
					rooms: [{ id: 'chat-42', title: 'Alice' }],
				},
			],
			actions: [actionA, actionB],
		});

		const pA = store.runPluginMessageAction(actionA, pluginMsg);
		const pB = store.runPluginMessageAction(actionB, pluginMsg);
		const keyA = pluginActionKey(actionA.pluginId, actionA.id, pluginMsg.id);
		const keyB = pluginActionKey(actionB.pluginId, actionB.id, pluginMsg.id);
		expect(store.pluginActionBusy[keyA]).toBe(true);
		expect(store.pluginActionBusy[keyB]).toBe(true);

		await store.runPluginMessageAction(actionA, pluginMsg);
		expect(runAction).toHaveBeenCalledTimes(2);

		resolveA();
		await pA;
		expect(store.pluginActionBusy[keyA]).toBeUndefined();
		expect(store.pluginActionBusy[keyB]).toBe(true);

		resolveB();
		await pB;
		expect(Object.keys(store.pluginActionBusy)).toEqual([]);
	});
});

describe('MessageBubble and SendToAgentDialog UI', () => {
	it('renders Draft with AI, Send to Agent, Create Task and matching custom actions on plugin messages', async () => {
		const onDraftWithAi = jest.fn();
		const onSendToAgent = jest.fn();
		const onCreateTask = jest.fn();
		const onRunPluginAction = jest.fn();
		const customAction: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.tg-inbox',
			pluginName: 'Telegram',
			id: 'tmgr.tg-inbox.summarize',
			title: 'Summarize',
			scope: 'provider',
		};
		const otherPluginAction: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.slack-inbox',
			pluginName: 'Slack',
			id: 'tmgr.slack-inbox.other',
			title: 'Other',
			scope: 'provider',
		};

		const view = mountDom('MessageBubble', {
			message: pluginMsg,
			pluginActions: [customAction, otherPluginAction],
			onDraftWithAi,
			onSendToAgent,
			onCreateTask,
			onRunPluginAction,
		});
		await nextTick();

		const draftBtn = view.el.querySelector<HTMLButtonElement>(
			'[data-testid="msg-action-draft-ai"]',
		);
		const sendAgentBtn = view.el.querySelector<HTMLButtonElement>(
			'[data-testid="msg-action-send-agent"]',
		);
		const createTaskBtn = view.el.querySelector<HTMLButtonElement>(
			'[data-testid="msg-action-create-task"]',
		);
		const customBtn = view.el.querySelector<HTMLButtonElement>(
			'[data-testid="plugin-action-tmgr.tg-inbox.summarize"]',
		);
		const otherBtn = view.el.querySelector<HTMLButtonElement>(
			'[data-testid="plugin-action-tmgr.slack-inbox.other"]',
		);

		expect(draftBtn).not.toBeNull();
		expect(sendAgentBtn).not.toBeNull();
		expect(createTaskBtn).not.toBeNull();
		expect(customBtn).not.toBeNull();
		expect(otherBtn).toBeNull();

		draftBtn!.click();
		sendAgentBtn!.click();
		createTaskBtn!.click();
		customBtn!.click();

		expect(onDraftWithAi).toHaveBeenCalledWith(pluginMsg);
		expect(onSendToAgent).toHaveBeenCalledWith(pluginMsg);
		expect(onCreateTask).toHaveBeenCalledWith(pluginMsg);
		expect(onRunPluginAction).toHaveBeenCalledWith({
			action: customAction,
			message: pluginMsg,
		});
		view.unmount();
	});

	it('hides plugin bridge actions on non-plugin messages while still showing scope=all custom actions', async () => {
		const globalAction: ManagerChatActionSnapshot = {
			pluginId: 'tmgr.notes',
			pluginName: 'Notes',
			id: 'tmgr.notes.save',
			title: 'Save note',
			scope: 'all',
		};
		const view = mountDom('MessageBubble', {
			message: managerMsg,
			pluginActions: [globalAction],
		});
		await nextTick();

		expect(
			view.el.querySelector('[data-testid="msg-action-draft-ai"]'),
		).toBeNull();
		expect(
			view.el.querySelector('[data-testid="msg-action-send-agent"]'),
		).toBeNull();
		expect(
			view.el.querySelector('[data-testid="msg-action-create-task"]'),
		).toBeNull();
		expect(
			view.el.querySelector('[data-testid="plugin-action-tmgr.notes.save"]'),
		).not.toBeNull();
		view.unmount();
	});

	it('SendToAgentDialog lists target rooms and emits picked roomKey', async () => {
		const onPick = jest.fn();
		const onCancel = jest.fn();
		const rooms: RoomInfo[] = [
			{
				room: { kind: 'manager', machine: 'mac' },
				title: 'Manager',
				local: true,
			},
			{
				room: { kind: 'session', machine: 'mac', session: 's_1234567890' },
				title: 'Frontend Agent',
				agent: 'claude',
			},
		];
		const view = mountDom('SendToAgentDialog', {
			rooms,
			excerpt: 'Can we move the release to Friday?',
			onPick,
			onCancel,
		});
		await nextTick();

		const targetKey = roomKey(rooms[1].room);
		const btn = view.el.querySelector<HTMLButtonElement>(
			`[data-testid="send-agent-target-${targetKey}"]`,
		);
		expect(btn).not.toBeNull();
		btn!.click();
		expect(onPick).toHaveBeenCalledWith(targetKey);

		view.el
			.querySelector<HTMLButtonElement>('[data-testid="send-to-agent-cancel"]')!
			.click();
		expect(onCancel).toHaveBeenCalled();
		view.unmount();
	});
});
