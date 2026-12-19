import { ref, shallowRef } from 'vue';
import type { ManagerChatMessageSpec, ManagerChatRoomSpec } from './broker';
import type {
	ManagerChatActionSnapshot,
	ManagerChatProviderSnapshot,
	ManagerChatPushedMessages,
	ManagerChatSnapshot,
	PluginHost,
} from './host';

export const MANAGER_CHAT_SNAPSHOT = 'plugin-manager-chat://snapshot';
export const MANAGER_CHAT_MESSAGES = 'plugin-manager-chat://messages';
export const MANAGER_CHAT_REQUEST = 'plugin-manager-chat://request';
export const MANAGER_CHAT_CALL = 'plugin-manager-chat://call';
export const MANAGER_CHAT_RESULT = 'plugin-manager-chat://result';

export const MANAGER_CHAT_CALL_TIMEOUT_MS = 30_000;

export type ManagerChatRelayOp =
	'getHistory' | 'sendMessage' | 'refreshRooms' | 'runAction';

export interface ManagerChatCallRequest {
	requestId: string;
	label: string;
	token: string;
	op: ManagerChatRelayOp;
	pluginId: string;
	providerId?: string;
	roomId?: string;
	actionId?: string;
	args?: Record<string, unknown>;
}

export interface ManagerChatCallResult {
	requestId: string;
	ok: boolean;
	value?: unknown;
	error?: string;
}

export type ManagerChatRelaySend = (
	target: string | null,
	channel: string,
	payload: Record<string, unknown>,
) => unknown;

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

const isText = (value: unknown): value is string =>
	typeof value === 'string' && value.length > 0;

export const isManagerWindowLabel = (label: unknown): label is string =>
	typeof label === 'string' &&
	(label === 'manager' ||
		(label.startsWith('manager-chat-') &&
			/^[a-z0-9-]+$/i.test(label) &&
			label.length <= 80));

export const MANAGER_CHAT_RELAY_TOKEN_KEY = 'tmgr.managerChatRelay.token.v1';

const generateRelayToken = (): string => {
	if (
		typeof crypto !== 'undefined' &&
		typeof crypto.getRandomValues === 'function'
	) {
		const bytes = new Uint8Array(24);
		crypto.getRandomValues(bytes);
		return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
	}
	return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}-${Math.random().toString(36).slice(2)}`;
};

export const readRelayToken = (): string | null => {
	try {
		const v = localStorage.getItem(MANAGER_CHAT_RELAY_TOKEN_KEY);
		return isText(v) ? v : null;
	} catch {
		return null;
	}
};

export const writeRelayToken = (token: string): void => {
	try {
		localStorage.setItem(MANAGER_CHAT_RELAY_TOKEN_KEY, token);
	} catch {
		// ignore storage errors in restricted environments
	}
};

export const parseManagerChatRequest = (
	payload: unknown,
): { label: string; token: string } | null =>
	isRecord(payload) &&
	isManagerWindowLabel(payload.label) &&
	isText(payload.token)
		? { label: payload.label, token: payload.token }
		: null;

export const parseManagerChatSnapshot = (
	payload: unknown,
): ManagerChatSnapshot | null => {
	if (
		!isRecord(payload) ||
		!Array.isArray(payload.providers) ||
		!Array.isArray(payload.actions)
	)
		return null;
	const providers: ManagerChatProviderSnapshot[] = [];
	for (const raw of payload.providers) {
		if (
			!isRecord(raw) ||
			!isText(raw.pluginId) ||
			!isText(raw.pluginName) ||
			!isText(raw.providerId) ||
			!isText(raw.title) ||
			typeof raw.canSend !== 'boolean' ||
			!Array.isArray(raw.rooms)
		)
			return null;
		providers.push({
			pluginId: raw.pluginId,
			pluginName: raw.pluginName,
			providerId: raw.providerId,
			title: raw.title,
			...(typeof raw.icon === 'string' ? { icon: raw.icon } : {}),
			canSend: raw.canSend,
			rooms: raw.rooms as ManagerChatRoomSpec[],
		});
	}
	const actions: ManagerChatActionSnapshot[] = [];
	for (const raw of payload.actions) {
		if (
			!isRecord(raw) ||
			!isText(raw.pluginId) ||
			!isText(raw.pluginName) ||
			!isText(raw.id) ||
			!isText(raw.title) ||
			(raw.scope !== 'provider' && raw.scope !== 'all')
		)
			return null;
		actions.push({
			pluginId: raw.pluginId,
			pluginName: raw.pluginName,
			id: raw.id,
			title: raw.title,
			...(typeof raw.icon === 'string' ? { icon: raw.icon } : {}),
			scope: raw.scope,
		});
	}
	return { providers, actions };
};

export const parseManagerChatMessages = (
	payload: unknown,
): ManagerChatPushedMessages | null => {
	if (
		!isRecord(payload) ||
		!isText(payload.pluginId) ||
		!isText(payload.providerId) ||
		!isText(payload.roomId) ||
		!Array.isArray(payload.messages)
	)
		return null;
	return {
		pluginId: payload.pluginId,
		providerId: payload.providerId,
		roomId: payload.roomId,
		messages: payload.messages as ManagerChatMessageSpec[],
	};
};

const VALID_OPS = new Set<string>([
	'getHistory',
	'sendMessage',
	'refreshRooms',
	'runAction',
]);

export const parseManagerChatCall = (
	payload: unknown,
): ManagerChatCallRequest | null => {
	if (
		!isRecord(payload) ||
		!isText(payload.requestId) ||
		!isManagerWindowLabel(payload.label) ||
		!isText(payload.token) ||
		!isText(payload.op) ||
		!VALID_OPS.has(payload.op) ||
		!isText(payload.pluginId)
	)
		return null;
	return {
		requestId: payload.requestId,
		label: payload.label,
		token: payload.token,
		op: payload.op as ManagerChatRelayOp,
		pluginId: payload.pluginId,
		...(isText(payload.providerId) ? { providerId: payload.providerId } : {}),
		...(isText(payload.roomId) ? { roomId: payload.roomId } : {}),
		...(isText(payload.actionId) ? { actionId: payload.actionId } : {}),
		...(isRecord(payload.args) ? { args: payload.args } : {}),
	};
};

export const parseManagerChatResult = (
	payload: unknown,
): ManagerChatCallResult | null => {
	if (
		!isRecord(payload) ||
		!isText(payload.requestId) ||
		typeof payload.ok !== 'boolean'
	)
		return null;
	return {
		requestId: payload.requestId,
		ok: payload.ok,
		...(payload.ok ? { value: payload.value } : {}),
		...(!payload.ok && typeof payload.error === 'string'
			? { error: payload.error }
			: {}),
	};
};

const errorMessage = (error: unknown) =>
	error instanceof Error ? error.message : String(error);

export interface ManagerChatRelayHostDeps {
	send: ManagerChatRelaySend;
	token: string;
	getSnapshot: () => ManagerChatSnapshot;
	getHistory: (
		pluginId: string,
		providerId: string,
		roomId: string,
		opts?: { beforeId?: string; limit?: number },
	) => Promise<{ messages: ManagerChatMessageSpec[]; hasMore?: boolean }>;
	sendMessage: (
		pluginId: string,
		providerId: string,
		roomId: string,
		input: { text: string; replyToId?: string },
	) => Promise<{ message: ManagerChatMessageSpec }>;
	refreshRooms: (
		pluginId: string,
		providerId: string,
	) => Promise<ManagerChatRoomSpec[]>;
	runAction: (
		pluginId: string,
		actionId: string,
		ctx: {
			roomKey: string;
			pluginId?: string;
			roomId: string;
			message: ManagerChatMessageSpec;
		},
	) => Promise<void>;
}

/** Main-window side: delivers plugin chat state only to registered Manager / pop-out windows. */
export const createManagerChatRelayHost = (deps: ManagerChatRelayHostDeps) => {
	const subscribers = new Set<string>();
	const snapshotPayload = (): Record<string, unknown> => {
		const snap = deps.getSnapshot();
		return {
			token: deps.token,
			providers: snap.providers,
			actions: snap.actions,
		};
	};
	const sendToSubscribers = async (
		channel: string,
		payload: Record<string, unknown>,
	) => {
		for (const label of [...subscribers]) {
			try {
				await deps.send(label, channel, payload);
			} catch {
				subscribers.delete(label);
			}
		}
	};
	return {
		broadcastSnapshot: () =>
			sendToSubscribers(MANAGER_CHAT_SNAPSHOT, snapshotPayload()),
		broadcastMessages: (pushed: ManagerChatPushedMessages) =>
			sendToSubscribers(MANAGER_CHAT_MESSAGES, {
				token: deps.token,
				pluginId: pushed.pluginId,
				providerId: pushed.providerId,
				roomId: pushed.roomId,
				messages: pushed.messages,
			}),
		onRequest: (payload: unknown) => {
			const req = parseManagerChatRequest(payload);
			if (!req || req.token !== deps.token) return;
			subscribers.add(req.label);
			return deps.send(req.label, MANAGER_CHAT_SNAPSHOT, snapshotPayload());
		},
		onCall: async (payload: unknown) => {
			const req = parseManagerChatCall(payload);
			if (!req || req.token !== deps.token) return;
			subscribers.add(req.label);
			try {
				let value: unknown = null;
				if (req.op === 'getHistory') {
					if (!req.providerId || !req.roomId)
						throw new Error('providerId and roomId are required');
					value = await deps.getHistory(
						req.pluginId,
						req.providerId,
						req.roomId,
						req.args as { beforeId?: string; limit?: number } | undefined,
					);
				} else if (req.op === 'sendMessage') {
					if (!req.providerId || !req.roomId)
						throw new Error('providerId and roomId are required');
					value = await deps.sendMessage(
						req.pluginId,
						req.providerId,
						req.roomId,
						(req.args ?? {}) as { text: string; replyToId?: string },
					);
				} else if (req.op === 'refreshRooms') {
					if (!req.providerId) throw new Error('providerId is required');
					value = await deps.refreshRooms(req.pluginId, req.providerId);
				} else if (req.op === 'runAction') {
					if (!req.actionId) throw new Error('actionId is required');
					await deps.runAction(
						req.pluginId,
						req.actionId,
						(req.args ?? {}) as {
							roomKey: string;
							pluginId?: string;
							roomId: string;
							message: ManagerChatMessageSpec;
						},
					);
				}
				await deps.send(req.label, MANAGER_CHAT_RESULT, {
					token: deps.token,
					requestId: req.requestId,
					ok: true,
					value,
				});
			} catch (cause) {
				await deps.send(req.label, MANAGER_CHAT_RESULT, {
					token: deps.token,
					requestId: req.requestId,
					ok: false,
					error: errorMessage(cause),
				});
			}
		},
	};
};

export interface ManagerChatRelayClientDeps {
	label: string;
	send: ManagerChatRelaySend;
	getToken: () => string | null;
	timeoutMs?: number;
	nextId?: () => string;
}

/** Manager-window / pop-out side: holds reactive plugin provider state and invokes main-window plugin handlers. */
export const createManagerChatRelayClient = ({
	label,
	send,
	getToken,
	timeoutMs = MANAGER_CHAT_CALL_TIMEOUT_MS,
	nextId = () =>
		`${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`,
}: ManagerChatRelayClientDeps) => {
	const snapshot = ref<ManagerChatSnapshot>({ providers: [], actions: [] });
	const snapshotListeners = new Set<(snap: ManagerChatSnapshot) => void>();
	const messageListeners = new Set<
		(pushed: ManagerChatPushedMessages) => void
	>();
	const pending = new Map<string, (result: ManagerChatCallResult) => void>();

	const call = <T>(
		op: ManagerChatRelayOp,
		fields: Omit<
			ManagerChatCallRequest,
			'requestId' | 'label' | 'token' | 'op'
		>,
	): Promise<T> =>
		new Promise<T>((resolve, reject) => {
			const token = getToken();
			if (!token) {
				reject(new Error('Manager chat plugin relay is not authorized'));
				return;
			}
			const requestId = nextId();
			const timer = setTimeout(() => {
				pending.delete(requestId);
				reject(new Error('The main window did not answer'));
			}, timeoutMs);
			pending.set(requestId, (result) => {
				clearTimeout(timer);
				pending.delete(requestId);
				if (result.ok) resolve(result.value as T);
				else reject(new Error(result.error || 'Plugin call failed'));
			});
			Promise.resolve(
				send('main', MANAGER_CHAT_CALL, {
					requestId,
					label,
					token,
					op,
					...fields,
				}),
			).catch((cause) => {
				clearTimeout(timer);
				pending.delete(requestId);
				reject(cause instanceof Error ? cause : new Error(String(cause)));
			});
		});

	return {
		snapshot,
		requestSnapshot: () => {
			const token = getToken();
			if (!token) return;
			return send('main', MANAGER_CHAT_REQUEST, { label, token });
		},
		onSnapshot: (payload: unknown) => {
			const expected = getToken();
			if (!expected || !isRecord(payload) || payload.token !== expected) return;
			const parsed = parseManagerChatSnapshot(payload);
			if (!parsed) return;
			snapshot.value = parsed;
			for (const listener of snapshotListeners) listener(parsed);
		},
		onMessages: (payload: unknown) => {
			const expected = getToken();
			if (!expected || !isRecord(payload) || payload.token !== expected) return;
			const parsed = parseManagerChatMessages(payload);
			if (!parsed) return;
			for (const listener of messageListeners) listener(parsed);
		},
		onResult: (payload: unknown) => {
			const expected = getToken();
			if (!expected || !isRecord(payload) || payload.token !== expected) return;
			const result = parseManagerChatResult(payload);
			if (!result) return;
			pending.get(result.requestId)?.(result);
		},
		subscribeSnapshot: (listener: (snap: ManagerChatSnapshot) => void) => {
			snapshotListeners.add(listener);
			return () => {
				snapshotListeners.delete(listener);
			};
		},
		subscribeMessages: (
			listener: (pushed: ManagerChatPushedMessages) => void,
		) => {
			messageListeners.add(listener);
			return () => {
				messageListeners.delete(listener);
			};
		},
		getHistory: (
			pluginId: string,
			providerId: string,
			roomId: string,
			opts?: { beforeId?: string; limit?: number },
		) =>
			call<{ messages: ManagerChatMessageSpec[]; hasMore?: boolean }>(
				'getHistory',
				{ pluginId, providerId, roomId, args: opts as Record<string, unknown> },
			),
		sendMessage: (
			pluginId: string,
			providerId: string,
			roomId: string,
			input: { text: string; replyToId?: string },
		) =>
			call<{ message: ManagerChatMessageSpec }>('sendMessage', {
				pluginId,
				providerId,
				roomId,
				args: input as Record<string, unknown>,
			}),
		refreshRooms: (pluginId: string, providerId: string) =>
			call<ManagerChatRoomSpec[]>('refreshRooms', { pluginId, providerId }),
		runAction: (
			pluginId: string,
			actionId: string,
			ctx: {
				roomKey: string;
				pluginId?: string;
				roomId: string;
				message: ManagerChatMessageSpec;
			},
		) =>
			call<void>('runAction', {
				pluginId,
				actionId,
				args: ctx as unknown as Record<string, unknown>,
			}),
	};
};

export type ManagerChatRelayClient = ReturnType<
	typeof createManagerChatRelayClient
>;

const client = shallowRef<ManagerChatRelayClient | null>(null);
export const managerChatRelayClient = () => client.value;

const tauriSend: ManagerChatRelaySend = async (target, channel, payload) => {
	const { emit, emitTo } = await import('@tauri-apps/api/event');
	if (target === null) await emit(channel, payload);
	else await emitTo(target, channel, payload);
};

export const installManagerChatRelayHost = async (host: PluginHost) => {
	const { listen } = await import('@tauri-apps/api/event');
	const token = generateRelayToken();
	writeRelayToken(token);
	const relay = createManagerChatRelayHost({
		send: tauriSend,
		token,
		getSnapshot: () => host.managerChatSnapshot(),
		getHistory: (pluginId, providerId, roomId, opts) =>
			host.managerChatGetHistory(pluginId, providerId, roomId, opts),
		sendMessage: (pluginId, providerId, roomId, input) =>
			host.managerChatSendMessage(pluginId, providerId, roomId, input),
		refreshRooms: (pluginId, providerId) =>
			host.managerChatRefreshRooms(pluginId, providerId),
		runAction: (pluginId, actionId, ctx) =>
			host.managerChatRunAction(pluginId, actionId, ctx),
	});
	const unlistenReq = await listen(
		MANAGER_CHAT_REQUEST,
		({ payload }) =>
			void Promise.resolve(relay.onRequest(payload)).catch(() => {}),
	);
	const unlistenCall = await listen(
		MANAGER_CHAT_CALL,
		({ payload }) => void relay.onCall(payload),
	);
	const offChange = host.onManagerChatChange(
		() => void Promise.resolve(relay.broadcastSnapshot()).catch(() => {}),
	);
	const offMessages = host.onManagerChatMessages(
		(pushed) =>
			void Promise.resolve(relay.broadcastMessages(pushed)).catch(() => {}),
	);
	void Promise.resolve(relay.broadcastSnapshot()).catch(() => {});
	return () => {
		unlistenReq();
		unlistenCall();
		offChange();
		offMessages();
	};
};

export const installManagerChatRelayClient = async (label: string) => {
	const { listen } = await import('@tauri-apps/api/event');
	const created = createManagerChatRelayClient({
		label,
		send: tauriSend,
		getToken: readRelayToken,
	});
	client.value = created;
	const unlistenSnap = await listen(MANAGER_CHAT_SNAPSHOT, ({ payload }) =>
		created.onSnapshot(payload),
	);
	const unlistenMsgs = await listen(MANAGER_CHAT_MESSAGES, ({ payload }) =>
		created.onMessages(payload),
	);
	const unlistenRes = await listen(MANAGER_CHAT_RESULT, ({ payload }) =>
		created.onResult(payload),
	);
	await created.requestSnapshot();
	return {
		client: created,
		dispose: () => {
			unlistenSnap();
			unlistenMsgs();
			unlistenRes();
			if (client.value === created) client.value = null;
		},
	};
};
