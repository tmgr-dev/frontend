import variant from '@jitl/quickjs-wasmfile-release-sync';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import {
	newQuickJSWASMModuleFromVariant,
	type QuickJSWASMModule,
} from 'quickjs-emscripten-core';
import {
	createBroker,
	MANAGER_CHAT_MAX_BODY_BYTES,
	MANAGER_CHAT_MAX_PUSH_MESSAGES,
	MANAGER_CHAT_MAX_ROOMS,
	type DataApi,
	type ManagerChatMessageSpec,
	type ManagerChatRoomSpec,
} from '../broker';
import {
	createManagerChatRelayClient,
	createManagerChatRelayHost,
	isManagerWindowLabel,
	MANAGER_CHAT_CALL,
	MANAGER_CHAT_MESSAGES,
	MANAGER_CHAT_REQUEST,
	MANAGER_CHAT_RESULT,
	MANAGER_CHAT_SNAPSHOT,
	parseManagerChatCall,
	parseManagerChatMessages,
	parseManagerChatRequest,
	parseManagerChatSnapshot,
} from '../managerChatRelay';
import {
	parseManifest,
	PERMISSION_GROUPS,
	PLUGIN_API_VERSION,
} from '../manifest';
import { webRefusal } from '../webSupport';

const baseManifest = (
	permissions: string[] = ['managerChat:read'],
	engine = '^1.15',
) =>
	parseManifest({
		id: 'acme.tg',
		name: 'TG Inbox',
		version: '1.0.0',
		engines: { tmgr: engine },
		permissions,
	});

const stubApi = {} as DataApi;

const makeBroker = (
	permissions: string[] = ['managerChat:read'],
	opts: {
		engine?: string;
		now?: () => number;
		sleep?: (ms: number) => Promise<void>;
		withManagerChat?: boolean;
	} = {},
) => {
	const providers: unknown[] = [];
	const roomUpdates: { providerId: string; rooms: ManagerChatRoomSpec[] }[] =
		[];
	const pushed: {
		providerId: string;
		roomId: string;
		messages: ManagerChatMessageSpec[];
	}[] = [];
	const actions: unknown[] = [];
	const broker = createBroker({
		manifest: baseManifest(permissions, opts.engine ?? '^1.15'),
		workspace: { id: -1, code: 'local', name: 'Local', kind: 'local' },
		currentWorkspaceId: () => -1,
		api: stubApi,
		settings: () => ({}),
		notify: () => undefined,
		setStatusBarItem: () => undefined,
		setViewBadge: () => undefined,
		refresh: () => undefined,
		register: () => undefined,
		log: () => undefined,
		now: opts.now ?? (() => 10_000),
		sleep: opts.sleep ?? (() => Promise.resolve()),
		managerChat:
			opts.withManagerChat === false
				? undefined
				: {
						registerProvider: (p) => providers.push(p),
						updateRooms: (providerId, rooms) =>
							roomUpdates.push({ providerId, rooms }),
						pushMessages: (providerId, roomId, messages) =>
							pushed.push({ providerId, roomId, messages }),
						registerMessageAction: (a) => actions.push(a),
					},
	});
	return { broker, providers, roomUpdates, pushed, actions };
};

describe('manifest & API 1.15 permissions', () => {
	it('bumps PLUGIN_API_VERSION to 1.15 and groups managerChat permissions', () => {
		expect(PLUGIN_API_VERSION).toBe('1.15');
		expect(PERMISSION_GROUPS['Changes the interface']).toContain(
			'managerChat:read',
		);
		expect(PERMISSION_GROUPS['Reaches outside the app']).toContain(
			'managerChat:send',
		);
	});

	it('requires engines.tmgr ^1.15 for managerChat permissions and read for send', () => {
		expect(() => baseManifest(['managerChat:read'], '^1.14')).toThrow(
			'managerChat:read needs engines.tmgr ^1.15',
		);
		expect(() => baseManifest(['managerChat:send'], '^1.14')).toThrow(
			'managerChat:send needs engines.tmgr ^1.15',
		);
		expect(() => baseManifest(['managerChat:send'], '^1.15')).toThrow(
			'managerChat:send needs managerChat:read',
		);
		expect(
			baseManifest(['managerChat:read', 'managerChat:send'], '^1.15')
				.permissions,
		).toEqual(['managerChat:read', 'managerChat:send']);
	});

	it('refuses managerChat plugins in web builds', () => {
		const pkg = {
			manifest: baseManifest(['managerChat:read']),
			code: '',
			source: 'installed' as const,
		};
		expect(webRefusal(pkg)).toContain('managerChat:read');
	});
});

describe('broker managerChat gating and limits', () => {
	it('denies managerChat calls without managerChat:read', async () => {
		const { broker } = makeBroker([]);
		await expect(
			broker.call('managerChat.registerProvider', {
				id: 'telegram',
				title: 'Telegram',
				canSend: false,
			}),
		).rejects.toMatchObject({ code: 'PERMISSION_DENIED' });
	});

	it('clamps canSend to false when managerChat:send is not granted', async () => {
		const { broker, providers } = makeBroker(['managerChat:read']);
		await broker.call('managerChat.registerProvider', {
			id: 'telegram',
			title: 'Telegram',
			canSend: true,
		});
		expect(providers).toEqual([
			{ id: 'telegram', title: 'Telegram', icon: undefined, canSend: false },
		]);

		const withSend = makeBroker(['managerChat:read', 'managerChat:send']);
		await withSend.broker.call('managerChat.registerProvider', {
			id: 'telegram',
			title: 'Telegram',
			canSend: true,
		});
		expect(withSend.providers).toEqual([
			{ id: 'telegram', title: 'Telegram', icon: undefined, canSend: true },
		]);
	});

	it('enforces room count, pushMessages count, and 64 KiB bodyMd limits', async () => {
		const { broker } = makeBroker(['managerChat:read']);
		await broker.call('managerChat.registerProvider', {
			id: 'telegram',
			title: 'Telegram',
			canSend: false,
		});

		const tooManyRooms = Array.from(
			{ length: MANAGER_CHAT_MAX_ROOMS + 1 },
			(_, i) => ({ id: `r${i}`, title: `Room ${i}` }),
		);
		await expect(
			broker.call('managerChat.updateRooms', {
				providerId: 'telegram',
				rooms: tooManyRooms,
			}),
		).rejects.toMatchObject({ code: 'INVALID_PARAMS' });

		const tooManyMsgs = Array.from(
			{ length: MANAGER_CHAT_MAX_PUSH_MESSAGES + 1 },
			(_, i) => ({
				id: `m${i}`,
				roomId: 'c1',
				authorName: 'Alice',
				authorId: 'u1',
				tsMs: 1000 + i,
				bodyMd: 'hi',
			}),
		);
		await expect(
			broker.call('managerChat.pushMessages', {
				providerId: 'telegram',
				roomId: 'c1',
				messages: tooManyMsgs,
			}),
		).rejects.toMatchObject({ code: 'INVALID_PARAMS' });

		await expect(
			broker.call('managerChat.pushMessages', {
				providerId: 'telegram',
				roomId: 'c1',
				messages: [
					{
						id: 'm1',
						roomId: 'c1',
						authorName: 'Alice',
						authorId: 'u1',
						tsMs: 1000,
						bodyMd: 'a'.repeat(MANAGER_CHAT_MAX_BODY_BYTES + 1),
					},
				],
			}),
		).rejects.toMatchObject({ code: 'INVALID_PARAMS' });
	});

	it('rate-limits updateRooms to 1/sec with last-wins coalescing', async () => {
		let now = 10_000;
		const waits: { ms: number; resolve: () => void }[] = [];
		const { broker, roomUpdates } = makeBroker(['managerChat:read'], {
			now: () => now,
			sleep: (ms) =>
				new Promise<void>((resolve) => {
					waits.push({ ms, resolve });
				}),
		});
		await broker.call('managerChat.registerProvider', {
			id: 'telegram',
			title: 'Telegram',
			canSend: false,
		});

		await broker.call('managerChat.updateRooms', {
			providerId: 'telegram',
			rooms: [{ id: '1', title: 'First' }],
		});
		expect(roomUpdates).toHaveLength(1);
		expect(roomUpdates[0].rooms[0].title).toBe('First');

		now = 10_200;
		const p1 = broker.call('managerChat.updateRooms', {
			providerId: 'telegram',
			rooms: [{ id: '1', title: 'Second (dropped)' }],
		});
		const p2 = broker.call('managerChat.updateRooms', {
			providerId: 'telegram',
			rooms: [{ id: '1', title: 'Third (wins)' }],
		});
		expect(waits).toHaveLength(1);
		expect(waits[0].ms).toBe(800);
		now = 11_000;
		waits[0].resolve();
		await Promise.all([p1, p2]);
		expect(roomUpdates).toHaveLength(2);
		expect(roomUpdates[1].rooms[0].title).toBe('Third (wins)');
	});

	it('requires message action ids to start with <pluginId>.', async () => {
		const { broker, actions } = makeBroker(['managerChat:read']);
		await expect(
			broker.call('managerChat.registerMessageAction', {
				id: 'other.reply',
				title: 'Reply',
			}),
		).rejects.toMatchObject({ code: 'INVALID_PARAMS' });
		await broker.call('managerChat.registerMessageAction', {
			id: 'acme.tg.open',
			title: 'Open in TG',
			scope: 'provider',
		});
		expect(actions).toEqual([
			{
				id: 'acme.tg.open',
				title: 'Open in TG',
				icon: undefined,
				scope: 'provider',
			},
		]);
	});
});

describe('managerChatRelay round trip', () => {
	const sampleSnapshot = {
		providers: [
			{
				pluginId: 'acme.tg',
				pluginName: 'TG Inbox',
				providerId: 'telegram',
				title: 'Telegram',
				canSend: true,
				rooms: [{ id: 'chat-1', title: 'Alice', unread: 2 }],
			},
		],
		actions: [
			{
				pluginId: 'acme.tg',
				pluginName: 'TG Inbox',
				id: 'acme.tg.mark',
				title: 'Mark read',
				scope: 'provider' as const,
			},
		],
	};

	it('validates relay payloads and rejects malformed ones', () => {
		expect(parseManagerChatSnapshot(sampleSnapshot)).toEqual(sampleSnapshot);
		expect(
			parseManagerChatSnapshot({ providers: 'bad', actions: [] }),
		).toBeNull();
		expect(
			parseManagerChatMessages({
				pluginId: 'acme.tg',
				providerId: 'telegram',
				roomId: 'chat-1',
				messages: [],
			}),
		).not.toBeNull();
		expect(parseManagerChatMessages({ pluginId: '' })).toBeNull();
		expect(
			parseManagerChatCall({
				requestId: 'r1',
				label: 'manager',
				token: 'secret-tok',
				op: 'getHistory',
				pluginId: 'acme.tg',
				providerId: 'telegram',
				roomId: 'chat-1',
			}),
		).not.toBeNull();
		expect(
			parseManagerChatCall({
				requestId: 'r1',
				label: 'manager',
				op: 'getHistory',
				pluginId: 'acme.tg',
			}),
		).toBeNull();
		expect(
			parseManagerChatCall({
				requestId: 'r1',
				label: 'manager',
				token: 'secret-tok',
				op: 'unknownOp',
				pluginId: 'acme.tg',
			}),
		).toBeNull();
		// Rejects non-Manager window labels on request and call
		expect(isManagerWindowLabel('manager')).toBe(true);
		expect(isManagerWindowLabel('manager-chat-abc-123')).toBe(true);
		expect(isManagerWindowLabel('plugin-view-evil')).toBe(false);
		expect(
			parseManagerChatRequest({
				label: 'plugin-view-evil',
				token: 'secret-tok',
			}),
		).toBeNull();
		expect(
			parseManagerChatCall({
				requestId: 'r1',
				label: 'plugin-view-evil',
				token: 'secret-tok',
				op: 'getHistory',
				pluginId: 'acme.tg',
			}),
		).toBeNull();
	});

	it('syncs snapshot, pushed messages, getHistory and sendMessage across windows', async () => {
		const getHistory = jest.fn().mockResolvedValue({
			messages: [
				{
					id: 'm1',
					roomId: 'chat-1',
					authorName: 'Alice',
					authorId: 'u1',
					tsMs: 1000,
					bodyMd: 'Hello!',
				},
			],
			hasMore: false,
		});
		const sendMessage = jest.fn().mockResolvedValue({
			message: {
				id: 'm2',
				roomId: 'chat-1',
				authorName: 'Me',
				authorId: 'self',
				isSelf: true,
				tsMs: 2000,
				bodyMd: 'Reply',
			},
		});

		let host!: ReturnType<typeof createManagerChatRelayHost>;
		let client!: ReturnType<typeof createManagerChatRelayClient>;
		const deliver = (
			_target: string | null,
			channel: string,
			payload: Record<string, unknown>,
		) => {
			if (channel === MANAGER_CHAT_REQUEST) host.onRequest(payload);
			if (channel === MANAGER_CHAT_CALL) void host.onCall(payload);
			if (channel === MANAGER_CHAT_SNAPSHOT) client.onSnapshot(payload);
			if (channel === MANAGER_CHAT_MESSAGES) client.onMessages(payload);
			if (channel === MANAGER_CHAT_RESULT) client.onResult(payload);
		};

		host = createManagerChatRelayHost({
			send: deliver,
			token: 'cap-token-1',
			getSnapshot: () => sampleSnapshot,
			getHistory,
			sendMessage,
			refreshRooms: jest.fn().mockResolvedValue([]),
			runAction: jest.fn().mockResolvedValue(undefined),
		});
		client = createManagerChatRelayClient({
			label: 'manager-chat-popout-1',
			send: deliver,
			getToken: () => 'cap-token-1',
			timeoutMs: 200,
		});

		await client.requestSnapshot();
		expect(client.snapshot.value).toEqual(sampleSnapshot);

		const pushedReceived: unknown[] = [];
		client.subscribeMessages((p) => pushedReceived.push(p));
		host.broadcastMessages({
			pluginId: 'acme.tg',
			providerId: 'telegram',
			roomId: 'chat-1',
			messages: [
				{
					id: 'm3',
					roomId: 'chat-1',
					authorName: 'Alice',
					authorId: 'u1',
					tsMs: 3000,
					bodyMd: 'Ping',
				},
			],
		});
		expect(pushedReceived).toHaveLength(1);

		const hist = await client.getHistory('acme.tg', 'telegram', 'chat-1', {
			limit: 50,
		});
		expect(hist.messages[0].bodyMd).toBe('Hello!');

		const sent = await client.sendMessage('acme.tg', 'telegram', 'chat-1', {
			text: 'Reply',
		});
		expect(sent.message.id).toBe('m2');
	});

	it('delivers snapshots and messages only to authorized manager window labels (rejecting wrong token & global broadcast)', async () => {
		const targets: (string | null)[] = [];
		const sendMessage = jest.fn();
		const host = createManagerChatRelayHost({
			send: (target) => {
				targets.push(target);
			},
			token: 'cap-token-2',
			getSnapshot: () => sampleSnapshot,
			getHistory: jest.fn(),
			sendMessage,
			refreshRooms: jest.fn(),
			runAction: jest.fn(),
		});
		// Unregistered non-manager label or wrong token is ignored
		host.onRequest({ label: 'plugin-window-1', token: 'cap-token-2' });
		host.onRequest({ label: 'manager', token: 'wrong-token' });
		await host.onCall({
			requestId: 'r-forged',
			label: 'manager',
			token: 'wrong-token',
			op: 'sendMessage',
			pluginId: 'acme.tg',
			providerId: 'telegram',
			roomId: 'chat-1',
			args: { text: 'spoofed' },
		});
		expect(sendMessage).not.toHaveBeenCalled();
		expect(targets).toEqual([]);
		// Broadcast with no subscribers sends nothing
		await host.broadcastSnapshot();
		expect(targets).toEqual([]);
		// Register authorized manager window -> receives targeted snapshot & messages (never target === null)
		host.onRequest({ label: 'manager', token: 'cap-token-2' });
		await host.broadcastMessages({
			pluginId: 'acme.tg',
			providerId: 'telegram',
			roomId: 'chat-1',
			messages: [],
		});
		expect(targets).toEqual(['manager', 'manager']);
		expect(targets).not.toContain(null);
	});
});

describe('plugin-sdk/testing QuickJS end-to-end managerChat', () => {
	const req = createRequire(__filename);
	const { createTestHost } = req(
		join(__dirname, '../../../plugin-sdk/testing/index.js'),
	);
	let quickjs: QuickJSWASMModule;
	beforeAll(async () => {
		quickjs = await newQuickJSWASMModuleFromVariant({
			...variant,
			importModuleLoader: async () =>
				require('@jitl/quickjs-wasmfile-release-sync/emscripten-module'),
		});
	});

	it('runs a QuickJS plugin with registerProvider, updateRooms, pushMessages, and sendMessage gating', async () => {
		const code = `
			tmgr.managerChat.registerProvider({
				id: 'tg',
				title: 'Telegram',
				async listRooms() {
					return [{ id: 'c1', title: 'Design Chat', unread: 1 }];
				},
				async getHistory(roomId) {
					return {
						messages: [{
							id: 'm1',
							roomId,
							authorName: 'Bob',
							authorId: 'u2',
							tsMs: 1234,
							bodyMd: '**Hello**'
						}],
						hasMore: false
					};
				},
				async sendMessage(roomId, input) {
					return {
						message: {
							id: 'm2',
							roomId,
							authorName: 'Me',
							authorId: 'me',
							isSelf: true,
							tsMs: 5678,
							bodyMd: input.text
						}
					};
				}
			});
			tmgr.events.on('app.started', async () => {
				await tmgr.managerChat.updateRooms('tg', [{ id: 'c1', title: 'Design Chat', unread: 3 }]);
				await tmgr.managerChat.pushMessages('tg', 'c1', [{
					id: 'm3',
					roomId: 'c1',
					authorName: 'Bob',
					authorId: 'u2',
					tsMs: 9999,
					bodyMd: 'Live update'
				}]);
			});
		`;

		const readOnlyHost = await createTestHost({
			manifest: {
				id: 'acme.tg',
				name: 'TG',
				version: '1.0.0',
				engines: { tmgr: '^1.15' },
				permissions: ['managerChat:read'],
			},
			code,
			quickjs,
		});
		await readOnlyHost.emit({ type: 'app.started' });
		expect(readOnlyHost.tmgr.managerChat.providers.tg.canSend).toBe(false);
		expect(readOnlyHost.tmgr.managerChat.rooms.tg[0].unread).toBe(3);
		expect(readOnlyHost.tmgr.managerChat.pushedMessages).toHaveLength(1);
		expect(await readOnlyHost.managerChatListRooms('tg')).toHaveLength(1);
		await expect(
			readOnlyHost.managerChatSendMessage('tg', 'c1', { text: 'Nope' }),
		).rejects.toMatchObject({ code: 'PERMISSION_DENIED' });
		readOnlyHost.dispose();

		const sendHost = await createTestHost({
			manifest: {
				id: 'acme.tg',
				name: 'TG',
				version: '1.0.0',
				engines: { tmgr: '^1.15' },
				permissions: ['managerChat:read', 'managerChat:send'],
			},
			code,
			quickjs,
		});
		expect(sendHost.tmgr.managerChat.providers.tg.canSend).toBe(true);
		const sent = await sendHost.managerChatSendMessage('tg', 'c1', {
			text: 'Ship it!',
		});
		expect(sent.message.bodyMd).toBe('Ship it!');
		sendHost.dispose();
	});
});
