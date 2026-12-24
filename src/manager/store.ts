import type {
	ManagerChatMessageSpec,
	ManagerChatRoomSpec,
} from '@/pluginSystem/broker';
import type {
	ManagerChatActionSnapshot,
	ManagerChatPushedMessages,
	ManagerChatSnapshot,
} from '@/pluginSystem/host';
import { readPlace, writePlace } from '@/utils/placeMemory';
import { computed, reactive, ref } from 'vue';
import {
	clearAllAlarms as clearStoredAlarms,
	deleteAlarm as deleteStoredAlarm,
	loadAlarmHistory,
	type AlarmHistoryEntry,
} from './alarmHistory';
import * as realApi from './api';
import {
	createDeliveryTracker,
	failureReason,
	isFailureNote,
	newMessageId,
	SEND_TIMEOUT_REASON,
	SENDING_MS,
	type Delivery,
	type Receipt,
} from './delivery';
import {
	foldedPredecessorKeys,
	handoffChain,
	resolveLatestSuccessorKey,
	stitchHandoffTimeline,
} from './handoff';
import { emitManulChatSent } from './mascot/manulEasterEggs';
import {
	firstEnabled,
	injectGate,
	isMentionStateRow,
	mentionCandidates,
	mentionHandleText,
	mentionQuery,
	mentionSupported,
	nextEnabled,
	stripMention,
	type MentionItem,
} from './mentions';
import { CLAUDE_MODEL_LABELS } from './models';
import {
	clearNewSessionDraft,
	DEFAULT_SPAWN_PROFILES,
	loadNewSessionDraft,
	saveNewSessionDraft,
} from './newSession';
import {
	buildPendingReply,
	primaryReplyToId,
	serializeRepliesAndBody,
	serializeReplyItem,
	type NewPendingReply,
	type PendingReply,
} from './pendingReplies';
import {
	mergeStagedDraftText,
	pluginActionKey,
	pluginActionsForMessage,
	toPluginActionMessage,
} from './pluginBridge';
import {
	appendAutoQuote,
	canQuoteMessageId,
	quoteBlock,
	removeAllAutoQuotes,
	removeAutoQuote,
	syncAutoQuotes,
	type MessageSelection,
	type SelectedQuote,
} from './quoteSelection';
import {
	combineMessageWithPastedBlocks,
	createPastedBlock,
	mergePastedBlocks,
	normalizePastedText,
	samePastedBlocks,
	type PastedBlock,
} from './smartPaste';
import {
	MAX_ATTACHMENTS,
	MAX_BODY_BYTES,
	roomKey,
	type ActivityEvent,
	type ActivityView,
	type Attachment,
	type AuditEntry,
	type ChatMessage,
	type ManagerAgentId,
	type ManagerAgentOption,
	type MentionReq,
	type ModelChoice,
	type OpenQuestion,
	type RoomInfo,
	type RoomRef,
	type SlashCommand,
	type SpawnAgent,
	type SpawnProfile,
	type SpawnRequest,
	type SpawnSessionResult,
	type SpawnTargets,
	type ToolCall,
} from './types';

export interface PluginChatBridge {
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
	refreshRooms?: (
		pluginId: string,
		providerId: string,
	) => Promise<ManagerChatRoomSpec[]>;
	runAction?: (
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

export interface ManagerApi {
	pluginChat?: PluginChatBridge;
	rooms: typeof realApi.managerRooms;
	history: typeof realApi.managerHistory;
	send: typeof realApi.managerSend;
	putBlob?: typeof realApi.managerPutBlob;
	commands: typeof realApi.managerCommands;
	search: typeof realApi.managerSearch;
	queued: typeof realApi.managerQueued;
	queuedWhy?: typeof realApi.managerQueuedWhy;
	cancel: typeof realApi.managerCancel;
	submitDraft?: typeof realApi.managerSubmitDraft;
	clearDraft?: typeof realApi.managerClearDraft;
	dismissQuestion?: typeof realApi.managerDismissQuestion;
	dismissAllQuestions?: typeof realApi.managerDismissAllQuestions;
	resolveDialog?: typeof realApi.managerResolveDialog;
	agentModels: typeof realApi.managerAgentModels;
	onMessage: typeof realApi.onManagerMessage;
	onActivity: typeof realApi.onManagerActivity;
	activitySnapshot?: typeof realApi.managerActivitySnapshot;
	onReceipt?: typeof realApi.onManagerReceipt;
	audit: typeof realApi.managerAudit;
	spawn: (req: SpawnRequest) => Promise<SpawnSessionResult | void>;
	spawnProfiles?: typeof realApi.managerSpawnProfiles;
	spawnTargets?: typeof realApi.managerSpawnTargets;
	availableAgents?: typeof realApi.managerAvailableAgents;
	startManager?: typeof realApi.managerStart;
	machineShow?: typeof realApi.managerMachineShow;
	machineAdd?: typeof realApi.managerMachineAdd;
	switchAgent: typeof realApi.managerSwitchAgent;
	stop: typeof realApi.managerStop;
	remove: typeof realApi.managerRemove;
	rename?: typeof realApi.managerRename;
	interrupt?: typeof realApi.managerInterrupt;
	lifecycle?: typeof realApi.managerLifecycle;
	caps?: typeof realApi.runnerCaps;
	status?: typeof realApi.runnerStatus;
	mentionInject?: typeof realApi.managerMentionInject;
}

export type PanelTab =
	| 'session'
	| 'artifacts'
	| 'hierarchy'
	| 'audit'
	| 'alarms'
	| 'encryption'
	| 'voice';

export const AGENT_MODELS: Record<SpawnAgent, string[]> = {
	claude: Object.keys(CLAUDE_MODEL_LABELS),
	codex: [
		'gpt-6.1-terra',
		'gpt-6.1-sol',
		'gpt-6-astra',
		'gpt-6-sol',
		'gpt-6-luna',
		'gpt-5.6-sol',
		'gpt-5.6-terra',
		'gpt-5.6-luna',
	],
	opencode: ['default'],
	agy: ['default'],
	'cursor-agent': ['default'],
	aider: ['default'],
};

const emptyForm = (): SpawnRequest => ({
	agent: 'claude-code',
	machine: '',
	folder: '',
	name: '',
	task: '',
	prompt: '',
	model: '',
	noSandbox: false,
	bypass: false,
	permissionCards: false,
	checkpoints: false,
});

export interface FileLike {
	name: string;
	type: string;
	size: number;
	sha256: string;
	blob?: Blob;
	previewable?: boolean;
}

const PAGE = 50;
export const MAX_FILE_BYTES = 25 * 1024 * 1024;
export const MAX_REMOTE_FILE_BYTES = 6 * 1024 * 1024;
const BLOB_CAP = 'chat.blob.v1';
const MANAGER_PLACE_KEY = 'tmgr.manager.lastRoom.v1';
const BLOBS_NEED_RUNNER =
	'Sending files needs the agent runner: turn it on in Settings → Agent runner and make sure it is running';
const RUNNER_UNUSABLE = ['disabled', 'absent'];
const BLOBS_NEED_UPDATE = 'Update tmgr on this machine to send files';
const BLOBS_NO_MENTION = 'Files cannot be sent with a mention';
const MAX_JUMP_PAGES = 20;
const LIFECYCLE_SHOW_POLLS = 25;
const LIFECYCLE_SHOW_WAIT_MS = 400;
type LifecycleOp = 'resume' | 'restart' | 'fork';
type ControlMode =
	| 'force'
	| 'delete'
	| 'clearClosed'
	| 'resume'
	| 'restart'
	| 'interrupt'
	| 'stop'
	| 'fork';
const LIFECYCLE_FLAG = {
	resume: 'can_resume',
	restart: 'can_restart',
	fork: 'can_fork',
} as const;
const QUEUE_POLL_MS = 2000;
const POST_SEND_POLLS = 3;
const ACTIVITY_TTL_MS = 60_000;
const MAX_TOOLS = 50;
const MAX_LABEL = 80;
const MAX_SUMMARY = 200;
const MAX_RESULT = 8 * (MAX_SUMMARY + 1);
const MAX_DIFF = 41 * (MAX_SUMMARY + 2);
const MAX_TOOL_MESSAGES = 200;

const capCalls = (calls: ToolCall[] | undefined): ToolCall[] =>
	Array.isArray(calls)
		? calls.slice(-MAX_TOOLS).map((c) => ({
				n: typeof c.n === 'number' ? c.n : undefined,
				name: String(c.name ?? '').slice(0, 60),
				summary: String(c.summary ?? '').slice(0, MAX_SUMMARY),
				result:
					typeof c.result === 'string'
						? c.result.slice(0, MAX_RESULT)
						: undefined,
				diff:
					typeof c.diff === 'string' ? c.diff.slice(0, MAX_DIFF) : undefined,
				running: c.running === true,
				error: c.error === true,
			}))
		: [];

const isOwnerTurn = (m: ChatMessage): boolean =>
	m.author.kind === 'owner' ||
	(m.author.kind === 'session' && m.room.kind === 'session' && !!m.user_turn);

const byTime = (a: ChatMessage, b: ChatMessage) =>
	a.ts_ms - b.ts_ms || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

const merge = (
	existing: ChatMessage[],
	incoming: ChatMessage[],
): ChatMessage[] => {
	const seen = new Set(existing.map((m) => m.id));
	const fresh = incoming.filter((m) => {
		if (seen.has(m.id)) return false;
		seen.add(m.id);
		return true;
	});
	if (!fresh.length) return existing;
	return [...existing, ...fresh].sort(byTime);
};

const slashName = (command: SlashCommand) => command.name.replace(/^\//, '');

class SendTimeout extends Error {}

const SEND_TIMEOUT_TEXT =
	'The message was not confirmed as sent in time; it may not have been sent. Retry is safe.';

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

const spawnErrorText = (e: unknown) =>
	errorText(e).replace(/^[a-z][a-z_]*:\s+/, '');

const CARDS_REFUSED = /permission cards from a link need/;

const remoteFilesRefusal = (
	files: { name: string; size: number }[],
): string | null => {
	const big = files.find((f) => f.size > MAX_REMOTE_FILE_BYTES);
	if (big) {
		return `${big.name} is larger than 6 MiB, the limit for another machine`;
	}
	const total = files.reduce((sum, f) => sum + f.size, 0);
	return total > MAX_FILE_BYTES
		? 'Files for another machine can be at most 25 MiB in total'
		: null;
};

export const createManagerStore = (api: ManagerApi) => {
	const commandCache = new Map<string, SlashCommand[]>();
	let searchSeq = 0;
	let queueSeq = 0;
	const modelsRequested = new Set<string>();
	let modelTouched = false;

	const unread = reactive({} as Record<string, number>);
	let queueTimer: ReturnType<typeof setInterval> | null = null;
	let postSendPolls = 0;
	const activityTimers = new Map<string, ReturnType<typeof setTimeout>>();
	const lastUsed = new Map<
		string,
		{ used: string[]; calls: ToolCall[]; at: number }
	>();
	const lastAssistantMsg = new Map<string, { id: string; at: number }>();
	let activityGen = 0;
	let roomsGen = 0;
	const activityRoomGen = new Map<string, number>();

	const tracker = createDeliveryTracker((id, d) => {
		if (d) store.delivery[id] = d;
		else delete store.delivery[id];
	});

	const toolOrder: string[] = [];
	const toolRoom = new Map<string, string>();

	const dropTools = (id: string) => {
		delete store.toolsByMessage[id];
		delete store.callsByMessage[id];
		toolRoom.delete(id);
	};

	const rememberTools = (
		id: string,
		key: string,
		used: string[],
		calls: ToolCall[],
	) => {
		store.toolsByMessage[id] = used;
		if (calls.length)
			store.callsByMessage[id] = calls.map((c) => ({ ...c, running: false }));
		toolRoom.set(id, key);
		toolOrder.push(id);
		while (toolOrder.length > MAX_TOOL_MESSAGES) {
			const old = toolOrder.shift();
			if (old) dropTools(old);
		}
	};

	const localHandoffFrom = new Map<string, string>();
	const predHistoryLoaded = new Set<string>();
	let pluginBridge: PluginChatBridge | null = api.pluginChat ?? null;
	let runnerRooms: RoomInfo[] = [];
	let pluginRooms: RoomInfo[] = [];
	let pluginEpochSeq = 0;
	const pluginRoomEpoch = new Map<string, number>();

	const pluginMessageToChatMessage = (
		room: RoomRef,
		m: ManagerChatMessageSpec,
	): ChatMessage => ({
		v: 1,
		id: m.id,
		room,
		author: m.isSelf
			? { kind: 'owner', id: m.authorId, name: m.authorName }
			: { kind: 'plugin', id: m.authorId, name: m.authorName },
		ts_ms: m.tsMs,
		kind: 'text',
		body_md: m.bodyMd,
		...(m.replyToId ? { reply_to: m.replyToId } : {}),
	});

	const syncMergedRooms = () => {
		store.rooms = [
			...[...runnerRooms].sort(
				(a, b) =>
					Number(b.room.kind === 'manager') - Number(a.room.kind === 'manager'),
			),
			...pluginRooms,
		];
	};

	const searchPluginMessages = (
		query: string,
		scopeKey: string | null,
	): ChatMessage[] => {
		const needle = query.trim().toLowerCase();
		if (!needle) return [];
		const hits: ChatMessage[] = [];
		for (const info of pluginRooms) {
			const k = roomKey(info.room);
			if (scopeKey && k !== scopeKey) continue;
			const list = store.messagesByRoom[k] ?? [];
			for (let i = list.length - 1; i >= 0; i--) {
				const m = list[i];
				if (m.body_md.toLowerCase().includes(needle)) {
					hits.push(m);
				}
			}
		}
		return hits.sort((a, b) => b.ts_ms - a.ts_ms);
	};

	const forgetRoom = (key: string) => {
		lastUsed.delete(key);
		lastAssistantMsg.delete(key);
		activityRoomGen.delete(key);
		localHandoffFrom.delete(key);
		delete store.olderExhaustedByRoom[key];
		predHistoryLoaded.delete(key);
		dropActivity(key);
		if (store.draftsByRoom[key]) {
			delete store.draftsByRoom[key];
			savedDraftRevByRoom.delete(key);
			pruneUnusedHeldFiles();
			revokeUnusedPreviews();
		}
		draftRevByRoom.delete(key);
		for (const [id, room] of [...toolRoom]) {
			if (room !== key) continue;
			dropTools(id);
			toolOrder.splice(toolOrder.indexOf(id), 1);
		}
	};

	const dropActivity = (key: string) => {
		const timer = activityTimers.get(key);
		if (timer) clearTimeout(timer);
		activityTimers.delete(key);
		delete store.activityByRoom[key];
	};

	const stopQueuePoll = () => {
		if (queueTimer) clearInterval(queueTimer);
		queueTimer = null;
	};

	let switchOriginActiveKey: string | null = null;
	let controlGen = 0;
	const switchRoom = (): RoomInfo | undefined =>
		store.switcher.key
			? store.rooms.find((r) => roomKey(r.room) === store.switcher.key)
			: undefined;

	const switchCacheKey = (agent: SpawnAgent, info?: RoomInfo): string =>
		info && info.local === false ? `${info.room.machine}:${agent}` : agent;

	const loadModels = async (agent: SpawnAgent, info?: RoomInfo) => {
		const isRemote = !!info && info.local === false;
		const cacheKey = switchCacheKey(agent, info);
		if ((!isRemote && agent === 'claude') || modelsRequested.has(cacheKey))
			return;
		modelsRequested.add(cacheKey);
		try {
			const list = isRemote
				? await api.agentModels(agent, info.room)
				: await api.agentModels(agent);
			if (!Array.isArray(list) || !list.length) return;
			store.switcher.choices[cacheKey] = list;
			const sw = store.switcher;
			if (
				sw.open &&
				!sw.busy &&
				sw.agent === agent &&
				switchCacheKey(sw.agent, switchRoom()) === cacheKey &&
				!modelTouched &&
				!list.some((m) => m.value === sw.model)
			)
				sw.model = list[0].value;
		} catch {
			modelsRequested.delete(cacheKey);
		}
	};

	const syncQueuePoll = () => {
		if (!store.queuedIds.length && postSendPolls <= 0) {
			stopQueuePoll();
			return;
		}
		if (queueTimer) return;
		queueTimer = setInterval(() => {
			if (!store.queuedIds.length)
				postSendPolls = Math.max(0, postSendPolls - 1);
			void store.refreshQueued();
		}, QUEUE_POLL_MS);
	};

	const replaceRow = (key: string, id: string, next: ChatMessage) => {
		const list = store.messagesByRoom[key] ?? [];
		const rest = list.filter((m) => m.id !== id && m.id !== next.id);
		store.messagesByRoom[key] = [...rest, next].sort(byTime);
	};

	const unsent = new Set<string>();
	const VALID_WIRE_MSG_ID = /^m_[0-9a-f]{32}$/;
	const persistedVoiceSummaries = new Set<string>();
	const inFlightVoiceSummaries = new Set<string>();
	const voiceWireIds = new Map<string, string>();

	const sendWithin = (ms: number, params: Parameters<ManagerApi['send']>[0]) =>
		new Promise<ChatMessage>((resolve, reject) => {
			const timer = setTimeout(() => reject(new SendTimeout()), ms);
			api.send(params).then(
				(sent) => {
					clearTimeout(timer);
					resolve(sent);
				},
				(e) => {
					clearTimeout(timer);
					reject(e);
				},
			);
		});
	const heldFiles = new Map<string, Blob>();
	const inFlightShas = new Map<string, number>();

	const holdInFlightShas = (attachments: Attachment[]) => {
		for (const sha of new Set(attachments.map((a) => a.sha256))) {
			inFlightShas.set(sha, (inFlightShas.get(sha) ?? 0) + 1);
		}
	};

	const releaseInFlightShas = (attachments: Attachment[]) => {
		for (const sha of new Set(attachments.map((a) => a.sha256))) {
			const next = (inFlightShas.get(sha) ?? 0) - 1;
			if (next > 0) inFlightShas.set(sha, next);
			else inFlightShas.delete(sha);
		}
	};

	let draftRevSeq = 0;
	const draftText = ref('');
	const draftRevByRoom = new Map<string, number>();
	const savedDraftRevByRoom = new Map<string, number>();

	const bumpActiveDraftRev = () => {
		if (store.activeKey) {
			draftRevByRoom.set(store.activeKey, ++draftRevSeq);
		}
	};

	const mergeDraftText = (base: string, incoming: string) =>
		base && incoming ? `${base}\n${incoming}` : base || incoming;

	const mergeAttachments = (base: Attachment[], incoming: Attachment[]) => {
		const out = [...base];
		const seen = new Set(out.map((a) => a.sha256));
		for (const att of incoming) {
			if (seen.has(att.sha256)) continue;
			seen.add(att.sha256);
			out.push(att);
		}
		return out;
	};

	const saveRoomDraft = (key: string | null) => {
		if (!key) return;
		if (
			draftText.value.length > 0 ||
			store.draft.attachments.length > 0 ||
			store.draft.pastedBlocks.length > 0
		) {
			const existing = store.draftsByRoom[key];
			if (existing) {
				store.draftsByRoom[key] = {
					text: mergeDraftText(existing.text, draftText.value),
					attachments: mergeAttachments(
						existing.attachments,
						store.draft.attachments,
					),
					pastedBlocks: mergePastedBlocks(
						existing.pastedBlocks,
						store.draft.pastedBlocks,
					),
				};
				savedDraftRevByRoom.set(key, ++draftRevSeq);
			} else {
				store.draftsByRoom[key] = {
					text: draftText.value,
					attachments: [...store.draft.attachments],
					pastedBlocks: store.draft.pastedBlocks.map((b) => ({ ...b })),
				};
				savedDraftRevByRoom.set(key, draftRevByRoom.get(key) ?? 0);
			}
		} else if (!store.draftsByRoom[key]) {
			delete store.draftsByRoom[key];
			savedDraftRevByRoom.delete(key);
		}
	};

	const restoreRoomDraft = (key: string) => {
		const saved = store.draftsByRoom[key];
		delete store.draftsByRoom[key];
		savedDraftRevByRoom.delete(key);
		draftRevByRoom.set(key, ++draftRevSeq);
		draftText.value = saved ? saved.text : '';
		store.draft.attachments = saved ? [...saved.attachments] : [];
		store.draft.pastedBlocks = saved
			? saved.pastedBlocks.map((b) => ({ ...b }))
			: [];
		trackedDraft = draftText.value;
	};

	const isShaActive = (sha: string) =>
		store.draft.attachments.some((a) => a.sha256 === sha) ||
		Object.entries(store.draftsByRoom).some(
			([k, d]) =>
				k !== store.activeKey && d.attachments.some((a) => a.sha256 === sha),
		) ||
		(inFlightShas.get(sha) ?? 0) > 0;

	const isShaRetainedByUnsent = (sha: string) => {
		if (unsent.size === 0) return false;
		for (const list of Object.values(store.messagesByRoom)) {
			for (const m of list) {
				if (unsent.has(m.id) && m.attachments?.some((a) => a.sha256 === sha)) {
					return true;
				}
			}
		}
		return false;
	};

	const pruneUnusedHeldFiles = () => {
		for (const sha of [...heldFiles.keys()]) {
			if (!isShaActive(sha) && !isShaRetainedByUnsent(sha)) {
				heldFiles.delete(sha);
			}
		}
	};

	const revokePreviewUrl = (url: string) => {
		if (
			typeof URL !== 'undefined' &&
			typeof URL.revokeObjectURL === 'function'
		) {
			URL.revokeObjectURL(url);
		}
	};

	const revokeUnusedPreviews = () => {
		for (const sha of Object.keys(store.attachmentPreviews)) {
			if (!isShaActive(sha)) {
				revokePreviewUrl(store.attachmentPreviews[sha]);
				delete store.attachmentPreviews[sha];
			}
		}
	};

	const revokeAllPreviews = () => {
		for (const sha of Object.keys(store.attachmentPreviews)) {
			revokePreviewUrl(store.attachmentPreviews[sha]);
			delete store.attachmentPreviews[sha];
		}
	};

	const deliver = async (job: {
		key: string;
		room: RoomRef;
		text: string;
		body: string;
		mention?: MentionReq;
		attachments: Attachment[];
		pastedBlocks?: PastedBlock[];
		replyTo?: string;
		fromDraft?: boolean;
		retryOf?: string;
		reuseId?: boolean;
		tsMs?: number;
	}): Promise<boolean> => {
		const { key, room, text, body, mention } = job;
		const fromDraft = job.fromDraft !== false;
		const startEpoch = store.draftEpoch;
		const startRev = draftRevByRoom.get(key) ?? 0;
		const sameAttachments = (a: Attachment[], b: Attachment[]) =>
			a.length === b.length &&
			a.every(
				(item, i) =>
					item.sha256 === b[i]?.sha256 &&
					item.name === b[i]?.name &&
					item.size === b[i]?.size,
			);
		if (new TextEncoder().encode(body).length > MAX_BODY_BYTES) {
			store.error = 'Message is larger than 64 KiB';
			return false;
		}
		const draftReply = store.activeKey === key ? store.replyTo : null;
		const draftQuotes =
			store.activeKey === key
				? store.selectedQuotes.map((q) => ({ ...q }))
				: [];
		const strippedText = draftQuotes.length
			? removeAllAutoQuotes(text, draftQuotes)
			: text;
		const draftPendingReplies = store.pendingReplies
			.filter((r) => r.roomKey === key)
			.map((r) => ({ ...r }));
		const sentPendingReplyIds = new Set(draftPendingReplies.map((r) => r.id));
		const files = job.attachments.filter((a) => heldFiles.has(a.sha256));
		holdInFlightShas(job.attachments);
		let id = '';
		let cleared = false;
		let clearedEpoch = -1;
		let clearedRev = -1;
		const draftAttachments = [...job.attachments];
		const jobPastedBlocks = (job.pastedBlocks ?? []).map((b) => ({ ...b }));
		try {
			if (files.length) {
				await store.loadCaps();
				await store.loadRooms().catch(() => undefined);
				const local = store.originLocal(key);
				const refusal = mention
					? BLOBS_NO_MENTION
					: local
						? RUNNER_UNUSABLE.includes(store.runnerState ?? '')
							? BLOBS_NEED_RUNNER
							: store.blobSupported
								? null
								: BLOBS_NEED_UPDATE
						: remoteFilesRefusal(job.attachments);
				if (refusal) {
					store.error = refusal;
					return false;
				}
			}
			id = job.reuseId && job.retryOf ? job.retryOf : newMessageId();
			const optimistic: ChatMessage = {
				v: 1,
				id,
				room,
				author: { kind: 'owner', id: 'owner' },
				ts_ms: job.tsMs ?? Date.now(),
				kind: 'text',
				body_md: body,
				...(job.attachments.length ? { attachments: job.attachments } : {}),
				...(job.replyTo ? { reply_to: job.replyTo } : {}),
			};
			store.messagesByRoom[key] = merge(store.messagesByRoom[key] ?? [], [
				optimistic,
			]);
			tracker.begin(id, !store.originLocal(key));
			if (job.retryOf && !job.reuseId) tracker.retried(job.retryOf);
			const clearActiveComposer = (targetKey: string) => {
				store.draftEpoch += 1;
				draftRevByRoom.set(targetKey, ++draftRevSeq);
				draftText.value = '';
				trackedDraft = '';
				store.draft.attachments = [];
				store.draft.pastedBlocks = [];
				delete store.draftsByRoom[targetKey];
				savedDraftRevByRoom.delete(targetKey);
				store.replyTo = null;
				store.selectedQuotes = [];
				store.pendingReplies = store.pendingReplies.filter(
					(r) => !sentPendingReplyIds.has(r.id),
				);
				store.closeSlash();
				store.mention.picked = null;
				store.closeMention();
			};
			cleared =
				fromDraft &&
				store.activeKey === key &&
				store.draftEpoch === startEpoch &&
				(draftRevByRoom.get(key) ?? 0) === startRev &&
				store.draft.text === text &&
				sameAttachments(store.draft.attachments, job.attachments) &&
				samePastedBlocks(store.draft.pastedBlocks, jobPastedBlocks);
			if (cleared) {
				clearActiveComposer(key);
				clearedEpoch = store.draftEpoch;
				clearedRev = draftRevByRoom.get(key) ?? 0;
			}
			for (const sha of new Set(files.map((a) => a.sha256))) {
				const blob = heldFiles.get(sha);
				if (!blob) continue;
				if (!api.putBlob) throw new Error(BLOBS_NEED_UPDATE);
				await api.putBlob(room, sha, new Uint8Array(await blob.arrayBuffer()));
			}
			const sent = await sendWithin(SENDING_MS, {
				id,
				ts_ms: optimistic.ts_ms,
				room,
				body_md: body,
				reply_to: job.replyTo,
				attachments: job.attachments,
				...(mention ? { mention } : {}),
			});
			store.error = null;
			store.slash.picked = null;
			if (fromDraft && !cleared) {
				const targetKey = resolveLatestSuccessorKey(store.rooms, key);
				const candidates = targetKey !== key ? [targetKey, key] : [key];
				for (const candidateKey of candidates) {
					if (
						store.activeKey === candidateKey &&
						(draftRevByRoom.get(candidateKey) ?? 0) === startRev &&
						(store.draft.text === text || store.draft.text === strippedText) &&
						sameAttachments(store.draft.attachments, job.attachments) &&
						samePastedBlocks(store.draft.pastedBlocks, jobPastedBlocks)
					) {
						clearActiveComposer(candidateKey);
						break;
					}
					if (
						store.activeKey !== candidateKey &&
						savedDraftRevByRoom.get(candidateKey) === startRev
					) {
						const saved = store.draftsByRoom[candidateKey];
						if (
							saved &&
							(saved.text === text || saved.text === strippedText) &&
							sameAttachments(saved.attachments, job.attachments) &&
							samePastedBlocks(saved.pastedBlocks, jobPastedBlocks)
						) {
							delete store.draftsByRoom[candidateKey];
							savedDraftRevByRoom.delete(candidateKey);
							if (sentPendingReplyIds.size > 0) {
								store.pendingReplies = store.pendingReplies.filter(
									(r) => !sentPendingReplyIds.has(r.id),
								);
							}
							break;
						}
					}
				}
			}
			unsent.delete(id);
			if (sent.id !== id) tracker.rename(id, sent.id);
			replaceRow(key, id, sent);
			tracker.accepted(sent.id);
			emitManulChatSent(strippedText || body);
			const pendingAnswers = (
				store.pendingAnswerQuestionsByRoom[key] ?? []
			).filter((entry) => body.includes(entry.quoteBlock));
			if (pendingAnswers.length) {
				const dismissedIds = new Set(pendingAnswers.map((entry) => entry.id));
				const remainingPending = (
					store.pendingAnswerQuestionsByRoom[key] ?? []
				).filter((entry) => !dismissedIds.has(entry.id));
				if (remainingPending.length) {
					store.pendingAnswerQuestionsByRoom[key] = remainingPending;
				} else {
					delete store.pendingAnswerQuestionsByRoom[key];
				}
				if (store.originLocal(key) && api.dismissQuestion) {
					void Promise.allSettled(
						pendingAnswers.map((entry) => api.dismissQuestion!(room, entry.id)),
					).then(() => store.loadRooms().catch(() => undefined));
				}
			}
			postSendPolls = POST_SEND_POLLS;
			void store.refreshQueued();
			return true;
		} catch (e) {
			const timedOut = e instanceof SendTimeout;
			const reason = timedOut ? SEND_TIMEOUT_REASON : errorText(e);
			store.error = timedOut ? SEND_TIMEOUT_TEXT : reason;
			if (id) {
				unsent.add(id);
				tracker.rejected(id, reason);
			}
			if (
				cleared &&
				store.activeKey === key &&
				store.draftEpoch === clearedEpoch &&
				(draftRevByRoom.get(key) ?? 0) === clearedRev &&
				!store.draft.text &&
				!store.draft.attachments.length &&
				!store.draft.pastedBlocks.length &&
				!store.replyTo &&
				!store.selectedQuotes.length
			) {
				if (draftPendingReplies.length > 0) {
					const existingIds = new Set(store.pendingReplies.map((r) => r.id));
					const toRestore = draftPendingReplies.filter(
						(r) => !existingIds.has(r.id),
					);
					if (toRestore.length > 0) {
						store.pendingReplies = [...store.pendingReplies, ...toRestore];
					}
				}
				store.draft.text = text;
				trackedDraft = text;
				store.draft.attachments = draftAttachments;
				store.draft.pastedBlocks = jobPastedBlocks.map((b) => ({ ...b }));
				store.replyTo = draftReply;
				store.selectedQuotes = syncAutoQuotes(
					store.draft.text,
					store.draft.text,
					draftQuotes,
				);
			}
			return false;
		} finally {
			releaseInFlightShas(job.attachments);
			pruneUnusedHeldFiles();
			revokeUnusedPreviews();
		}
	};

	let quoteSeq = 0;
	let pendingReplySeq = 0;
	let trackedDraft = '';
	let persistPlace = true;
	let lockedRoomKey: string | null = null;

	function insertPendingReply(
		input: NewPendingReply,
		requireActiveRoom: boolean,
	): PendingReply | null {
		const targetKey = input.roomKey;
		if (!targetKey) return null;
		if (requireActiveRoom && targetKey !== store.activeKey) return null;
		if (input.kind === 'message') {
			if (!input.messageId || !canQuoteMessageId(input.messageId)) {
				return null;
			}
			const source =
				input.source ??
				store.timelineMessages(targetKey).find((m) => m.id === input.messageId);
			if (!source) return null;
			const item = buildPendingReply(`pr_${++pendingReplySeq}`, {
				...input,
				source,
			});
			if (!item.excerpt) return null;
			if (targetKey === store.activeKey) {
				store.error = null;
				if (!store.replyTo) store.replyTo = source;
				bumpActiveDraftRev();
			}
			store.pendingReplies.push(item);
			return item;
		}
		if (!input.artifactName) return null;
		const item = buildPendingReply(`pr_${++pendingReplySeq}`, input);
		if (!item.excerpt && !item.comment) return null;
		if (targetKey === store.activeKey) {
			store.error = null;
			bumpActiveDraftRev();
		}
		store.pendingReplies.push(item);
		return item;
	}

	const store = reactive({
		rooms: [] as RoomInfo[],
		pluginActions: [] as ManagerChatActionSnapshot[],
		pluginActionBusy: {} as Record<string, boolean>,
		activeKey: null as string | null,
		messagesByRoom: {} as Record<string, ChatMessage[]>,
		olderExhaustedByRoom: {} as Record<string, boolean>,
		shownRooms: new Set<string>(),
		unreadByRoom: unread,
		unreadTotal: computed(() =>
			Object.values(unread).reduce((a, b) => a + b, 0),
		),
		queuedIds: [] as string[],
		queuedWhy: {} as Record<string, string>,
		effortPendingByRoom: {} as Record<string, boolean>,
		blobSupported: false,
		runnerState: null as string | null,
		delivery: {} as Record<string, Delivery>,
		activityByRoom: {} as Record<string, ActivityView>,
		toolsByMessage: {} as Record<string, string[]>,
		callsByMessage: {} as Record<string, ToolCall[]>,
		replyTo: null as ChatMessage | null,
		selectedQuotes: [] as SelectedQuote[],
		pendingReplies: [] as PendingReply[],
		draft: {
			get text(): string {
				return draftText.value;
			},
			set text(value: string) {
				if (value === draftText.value) return;
				draftText.value = value;
				bumpActiveDraftRev();
			},
			attachments: [] as Attachment[],
			pastedBlocks: [] as PastedBlock[],
		},
		draftsByRoom: {} as Record<
			string,
			{ text: string; attachments: Attachment[]; pastedBlocks: PastedBlock[] }
		>,
		attachmentPreviews: {} as Record<string, string>,
		draftEpoch: 0,
		terminalDraftBusyByRoom: {} as Record<string, boolean>,
		dialogBusyByRoom: {} as Record<string, boolean>,
		dialogErrorByRoom: {} as Record<string, string>,
		managerStart: {
			agents: [] as ManagerAgentOption[],
			loaded: false,
			agent: 'claude-code' as ManagerAgentId,
			top: false,
			busy: false,
			error: '',
		},
		questionsBusyByRoom: {} as Record<string, boolean>,
		pendingAnswerQuestionsByRoom: {} as Record<
			string,
			Array<{ id: string; quoteBlock: string }>
		>,
		slash: {
			open: false,
			query: '',
			items: [] as SlashCommand[],
			index: 0,
			picked: null as SlashCommand | null,
		},
		mention: {
			supported: false,
			open: false,
			items: [] as MentionItem[],
			index: 0,
			picked: null as MentionItem | null,
			confirm: null as
				| {
						kind: 'send';
						key: string;
						room: RoomRef;
						text: string;
						body: string;
						target: MentionItem;
						attachments: Attachment[];
						pastedBlocks: PastedBlock[];
						replyTo?: string;
				  }
				| { kind: 'inject'; message: ChatMessage }
				| null,
			injected: {} as Record<string, boolean>,
			injecting: {} as Record<string, boolean>,
		},
		search: {
			open: false,
			text: '',
			scopeKey: null as string | null,
			hits: [] as ChatMessage[],
		},
		focusId: null as string | null,
		error: null as string | null,
		panel: {
			tab: 'session' as PanelTab,
			audit: [] as AuditEntry[],
			auditLoaded: false,
			auditLoading: false,
			auditError: '',
			alarms: [] as AlarmHistoryEntry[],
			alarmsLoaded: false,
			alarmsLoading: false,
			alarmsError: '',
		},
		newSession: {
			open: false,
			busy: false,
			error: '',
			profiles: [...DEFAULT_SPAWN_PROFILES] as SpawnProfile[],
			targets: null as SpawnTargets | null,
			localLine: '',
			lineState: 'idle' as 'idle' | 'loading' | 'ready' | 'failed',
			pairBusy: false,
			pairError: '',
			paired: false,
			targetsSeq: 0,
			template: 'blank',
			hasDraft: false,
			form: emptyForm(),
		},
		control: {
			open: null as ControlMode | null,
			key: null as string | null,
			keys: [] as string[],
			busy: false,
			error: '',
			stillRunning: false,
			showNoSandbox: false,
			showBypass: false,
			noSandbox: false,
			bypass: false,
		},
		switcher: {
			open: false,
			busy: false,
			error: '',
			key: null as string | null,
			agent: 'claude' as SpawnAgent,
			model: AGENT_MODELS.claude[0],
			keepBypass: false,
			choices: {} as Partial<Record<SpawnAgent, ModelChoice[]>>,
		},

		get switchModels(): string[] {
			const info = switchRoom();
			const cacheKey = switchCacheKey(store.switcher.agent, info);
			const dynamic = store.switcher.choices[cacheKey];
			if (dynamic) return dynamic.map((m) => m.value);
			if (info && info.local === false) return ['default'];
			return AGENT_MODELS[store.switcher.agent];
		},

		get switchLabels(): Record<string, string> {
			const info = switchRoom();
			const cacheKey = switchCacheKey(store.switcher.agent, info);
			const dynamic = store.switcher.choices[cacheKey] ?? [];
			return Object.fromEntries(dynamic.map((m) => [m.value, m.label]));
		},

		get machines(): string[] {
			return [...new Set(store.rooms.map((r) => r.room.machine))];
		},

		roomRef(key: string): RoomRef | null {
			return store.rooms.find((r) => roomKey(r.room) === key)?.room ?? null;
		},

		ingest(message: ChatMessage) {
			const key = roomKey(message.room);
			const list = store.messagesByRoom[key] ?? [];
			const before = list.length;
			const next = merge(list, [message]);
			if (next.length === before) return;
			store.messagesByRoom[key] = next;
			if (
				message.author.kind === 'system' &&
				message.reply_to &&
				isFailureNote(message.body_md) &&
				next.some((m) => m.id === message.reply_to && m.author.kind === 'owner')
			) {
				store.ingestReceipt({
					id: message.reply_to,
					state: 'failed',
					reason: failureReason(message.body_md),
				});
			}
			if (
				message.kind === 'text' &&
				!isOwnerTurn(message) &&
				message.author.kind === message.room.kind
			) {
				const seen = lastUsed.get(key);
				if (seen && Date.now() - seen.at <= ACTIVITY_TTL_MS) {
					rememberTools(message.id, key, seen.used, seen.calls);
					lastAssistantMsg.delete(key);
				} else {
					lastAssistantMsg.set(key, { id: message.id, at: Date.now() });
				}
				lastUsed.delete(key);
				dropActivity(key);
			}
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (info && (!info.last || byTime(info.last, message) <= 0)) {
				info.last = message;
			}
			const unreadKey = resolveLatestSuccessorKey(store.rooms, key);
			if (
				unreadKey !== store.activeKey &&
				!isOwnerTurn(message) &&
				!isMentionStateRow(message)
			) {
				store.unreadByRoom[unreadKey] =
					(store.unreadByRoom[unreadKey] ?? 0) + 1;
			}
			if (key === store.activeKey) void store.refreshQueued();
			if (!info) void store.loadRooms();
		},

		ingestReceipt(receipt: Receipt) {
			if (!store.delivery[receipt.id]) {
				const own = Object.values(store.messagesByRoom)
					.flat()
					.find((m) => m.id === receipt.id && m.author.kind === 'owner');
				if (!own) return;
				tracker.begin(receipt.id, !store.originLocal(roomKey(own.room)));
			}
			tracker.receipt(receipt.id, receipt.state, receipt.reason);
		},

		async retry(id: string) {
			const d = store.delivery[id];
			if (!d || d.retried) return;
			for (const [key, list] of Object.entries(store.messagesByRoom)) {
				const m = list.find((x) => x.id === id);
				if (!m || m.mention) continue;
				await deliver({
					key,
					room: m.room,
					text: m.body_md,
					body: m.body_md,
					attachments: [...(m.attachments ?? [])],
					replyTo: m.reply_to,
					fromDraft: false,
					retryOf: id,
					reuseId: unsent.has(id),
					tsMs: m.ts_ms,
				});
				return;
			}
		},

		async loadManagerAgents() {
			if (!api.availableAgents) {
				store.managerStart.loaded = true;
				return;
			}
			try {
				const list = await api.availableAgents();
				store.managerStart.agents = list;
				const installed = list.filter((a) => a.installed);
				if (
					installed.length > 0 &&
					!installed.some((a) => a.id === store.managerStart.agent)
				) {
					store.managerStart.agent = installed[0].id;
				}
			} catch {
				store.managerStart.agents = [];
			} finally {
				store.managerStart.loaded = true;
			}
		},

		async startManager(
			agent?: ManagerAgentId,
			top?: boolean,
			restart?: boolean,
		): Promise<boolean> {
			if (!api.startManager || store.managerStart.busy) return false;
			const picked = agent ?? store.managerStart.agent;
			const useTop = restart ? top : (top ?? store.managerStart.top);
			if (!restart) {
				store.managerStart.agent = picked;
				store.managerStart.top = Boolean(useTop);
			}
			store.managerStart.busy = true;
			store.managerStart.error = '';
			try {
				await (restart
					? api.startManager(picked, useTop, true)
					: api.startManager(picked, useTop));
				await store.loadRooms();
				return true;
			} catch (e) {
				store.managerStart.error = spawnErrorText(e);
				return false;
			} finally {
				store.managerStart.busy = false;
			}
		},

		async startManagerAndResend(id: string): Promise<boolean> {
			for (const [key, list] of Object.entries(store.messagesByRoom)) {
				const m = list.find((x) => x.id === id);
				if (!m) continue;
				const info = store.rooms.find((r) => roomKey(r.room) === key);
				if (info?.manager_running === true) {
					await store.retry(id);
					return true;
				}
				break;
			}
			const ok = await store.startManager();
			if (!ok) return false;
			await store.retry(id);
			return true;
		},

		ingestActivity(event: ActivityEvent) {
			const key = roomKey(event.room);
			const cap = (text: string) => text.slice(0, MAX_LABEL);
			const used = event.used.slice(0, MAX_TOOLS).map(cap);
			const calls = capCalls(event.calls);
			dropActivity(key);
			if (event.state === 'working') {
				lastAssistantMsg.delete(key);
				if (used.length) lastUsed.set(key, { used, calls, at: Date.now() });
				store.activityByRoom[key] = {
					state: event.state,
					current: event.current === null ? null : cap(event.current),
					used,
					calls,
				};
			} else if (used.length) {
				const recent = lastAssistantMsg.get(key);
				if (
					recent &&
					Date.now() - recent.at <= ACTIVITY_TTL_MS &&
					!store.toolsByMessage[recent.id]
				) {
					rememberTools(recent.id, key, used, calls);
					lastAssistantMsg.delete(key);
					lastUsed.delete(key);
				} else {
					lastUsed.set(key, { used, calls, at: Date.now() });
				}
			} else {
				lastUsed.delete(key);
			}
			if (event.state === 'working' || lastUsed.has(key)) {
				activityTimers.set(
					key,
					setTimeout(() => {
						lastUsed.delete(key);
						dropActivity(key);
					}, ACTIVITY_TTL_MS),
				);
			}
		},

		async refreshQueued() {
			const seq = ++queueSeq;
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			if (!key || !room) {
				store.queuedIds = [];
				store.queuedWhy = {};
				syncQueuePoll();
				return;
			}
			const ids = await api.queued(room).catch(() => null);
			if (seq !== queueSeq || store.activeKey !== key) return;
			if (ids) {
				const why = ids.length
					? await api.queuedWhy?.(room).catch(() => ({}))
					: {};
				if (seq !== queueSeq || store.activeKey !== key) return;
				store.queuedIds = ids;
				store.queuedWhy = why ?? {};
			}
			syncQueuePoll();
		},

		async cancelQueued(id: string) {
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			if (!room) return;
			try {
				await api.cancel(room, id);
				store.error = null;
			} catch (e) {
				store.error = errorText(e);
			}
			await store.refreshQueued();
		},

		stopQueuePoll,

		setPluginChatBridge(bridge: PluginChatBridge | null) {
			pluginBridge = bridge;
		},

		ingestPluginSnapshot(snapshot: ManagerChatSnapshot) {
			const prevPluginKeys = new Set(pluginRooms.map((r) => roomKey(r.room)));
			const nextRooms: RoomInfo[] = [];
			const nextKeys = new Set<string>();
			for (const provider of snapshot.providers) {
				for (const r of provider.rooms) {
					const room: RoomRef = {
						kind: 'plugin',
						machine: '',
						plugin_id: provider.pluginId,
						provider_id: provider.providerId,
						external_room_id: r.id,
					};
					const k = roomKey(room);
					nextKeys.add(k);
					if (!pluginRoomEpoch.has(k)) {
						pluginRoomEpoch.set(k, ++pluginEpochSeq);
					}
					const existing = pluginRooms.find((p) => roomKey(p.room) === k);
					const lastFromSpec: ChatMessage | undefined = r.lastMessage
						? {
								v: 1,
								id: `plugin-last:${r.id}`,
								room,
								author: {
									kind: 'plugin',
									id: r.lastMessage.author || provider.providerId,
									name: r.lastMessage.author,
								},
								ts_ms: r.lastMessage.tsMs,
								kind: 'text',
								body_md: r.lastMessage.text,
							}
						: undefined;
					const last =
						existing?.last &&
						(!lastFromSpec || existing.last.ts_ms > lastFromSpec.ts_ms)
							? existing.last
							: lastFromSpec;
					const canSend = provider.canSend && r.readOnly !== true;
					nextRooms.push({
						room,
						title: r.title,
						subtitle: r.subtitle,
						plugin_id: provider.pluginId,
						provider_id: provider.providerId,
						provider_title: provider.title,
						provider_icon: provider.icon,
						read_only: !canSend,
						can_send: canSend,
						external_url: r.externalUrl,
						plugin_unread: r.unread,
						last,
					});
					if (k === store.activeKey) {
						store.unreadByRoom[k] = 0;
					} else if (typeof r.unread === 'number') {
						store.unreadByRoom[k] = r.unread;
					}
				}
			}
			pluginRooms = nextRooms;
			store.pluginActions = snapshot.actions;
			syncMergedRooms();
			let activeRemoved = false;
			for (const oldKey of prevPluginKeys) {
				if (!nextKeys.has(oldKey)) {
					if (oldKey === store.activeKey) activeRemoved = true;
					pluginRoomEpoch.delete(oldKey);
					delete store.unreadByRoom[oldKey];
					delete store.messagesByRoom[oldKey];
					forgetRoom(oldKey);
				}
			}
			if (activeRemoved) {
				store.activeKey = null;
				store.replyTo = null;
				store.selectedQuotes = [];
				if (!lockedRoomKey && store.rooms.length > 0) {
					void store.select(roomKey(store.rooms[0].room));
				}
			}
			if (lockedRoomKey && !store.activeKey && nextKeys.has(lockedRoomKey)) {
				void store.select(lockedRoomKey);
			}
		},

		ingestPluginMessages(pushed: ManagerChatPushedMessages) {
			const room: RoomRef = {
				kind: 'plugin',
				machine: '',
				plugin_id: pushed.pluginId,
				provider_id: pushed.providerId,
				external_room_id: pushed.roomId,
			};
			const k = roomKey(room);
			const info = pluginRooms.find(
				(r) => roomKey(r.room) === k && r.provider_id === pushed.providerId,
			);
			if (!info) return;
			const incoming = pushed.messages.map((m) =>
				pluginMessageToChatMessage(room, m),
			);
			const prev = store.messagesByRoom[k] ?? [];
			const prevIds = new Set(prev.map((m) => m.id));
			const added = incoming.filter((m) => !prevIds.has(m.id));
			const merged = merge(prev, incoming);
			store.messagesByRoom[k] = merged;
			const newest = merged[merged.length - 1];
			if (newest && (!info.last || newest.ts_ms >= info.last.ts_ms)) {
				info.last = newest;
			}
			if (k !== store.activeKey) {
				const unreadAdds = added.filter(
					(m) => m.author.kind !== 'owner',
				).length;
				if (unreadAdds > 0) {
					store.unreadByRoom[k] = (store.unreadByRoom[k] ?? 0) + unreadAdds;
				}
			}
		},

		async stageDraftInRoom(targetKey: string, text: string): Promise<boolean> {
			if (!text.trim()) return false;
			const targetRoom = store.roomRef(targetKey);
			if (!targetRoom || targetRoom.kind === 'plugin') return false;
			if (lockedRoomKey && targetKey !== lockedRoomKey) return false;
			await store.select(targetKey);
			if (store.activeKey !== targetKey) return false;
			store.draft.text = mergeStagedDraftText(store.draft.text, text);
			return true;
		},

		async runPluginMessageAction(
			action: ManagerChatActionSnapshot,
			message: ChatMessage,
		): Promise<void> {
			if (!pluginBridge?.runAction) return;
			const allowed = pluginActionsForMessage(
				store.pluginActions,
				message,
			).some(
				(candidate) =>
					candidate.id === action.id && candidate.pluginId === action.pluginId,
			);
			if (!allowed) return;
			const busyKey = pluginActionKey(action.pluginId, action.id, message.id);
			if (store.pluginActionBusy[busyKey]) return;
			store.pluginActionBusy[busyKey] = true;
			store.error = null;
			try {
				await pluginBridge.runAction(action.pluginId, action.id, {
					roomKey: roomKey(message.room),
					pluginId: message.room.plugin_id,
					roomId: message.room.external_room_id ?? roomKey(message.room),
					message: toPluginActionMessage(message),
				});
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.pluginActionBusy[busyKey];
			}
		},

		async loadRooms() {
			const gen = ++roomsGen;
			const rooms = await api.rooms();
			if (gen !== roomsGen) return;
			const prevRoomKeys = store.rooms.map((r) => roomKey(r.room));
			const normalized = rooms.map((r) => {
				if (r.handoff_from || r.room.kind !== 'session') return r;
				const fallback = localHandoffFrom.get(roomKey(r.room));
				return fallback && fallback !== r.room.session
					? { ...r, handoff_from: fallback }
					: r;
			});
			runnerRooms = normalized;
			syncMergedRooms();
			const live = new Set(store.rooms.map((r) => roomKey(r.room)));
			const predecessorKeys = new Set<string>(
				foldedPredecessorKeys(store.rooms),
			);
			for (const r of store.rooms) {
				if (r.room.kind === 'session' && r.handoff_from) {
					predecessorKeys.add(
						roomKey({
							kind: 'session',
							machine: r.room.machine,
							session: r.handoff_from,
						}),
					);
				}
			}
			let prunedMergedDrafts = false;
			for (const predKey of predecessorKeys) {
				const count = store.unreadByRoom[predKey] ?? 0;
				const head = resolveLatestSuccessorKey(store.rooms, predKey);
				if (count > 0) {
					if (head !== predKey && head !== store.activeKey) {
						store.unreadByRoom[head] = (store.unreadByRoom[head] ?? 0) + count;
					}
				}
				delete store.unreadByRoom[predKey];
				if (head === predKey) continue;
				for (const item of store.pendingReplies) {
					if (item.roomKey === predKey) item.roomKey = head;
				}
				const predDraft = store.draftsByRoom[predKey];
				if (!predDraft) continue;
				const predRev = savedDraftRevByRoom.get(predKey);
				delete store.draftsByRoom[predKey];
				savedDraftRevByRoom.delete(predKey);
				if (head === store.activeKey) {
					const pristine =
						!store.draft.text &&
						!store.draft.attachments.length &&
						!store.draft.pastedBlocks.length &&
						!store.replyTo &&
						!store.selectedQuotes.length &&
						!store.pendingReplies.some((r) => r.roomKey === head);
					if (pristine) {
						draftText.value = predDraft.text;
						store.draft.attachments = [...predDraft.attachments];
						store.draft.pastedBlocks = predDraft.pastedBlocks.map((b) => ({
							...b,
						}));
						trackedDraft = draftText.value;
						if (predRev !== undefined) draftRevByRoom.set(head, predRev);
					} else {
						draftText.value = mergeDraftText(draftText.value, predDraft.text);
						trackedDraft = draftText.value;
						store.draft.attachments = mergeAttachments(
							store.draft.attachments,
							predDraft.attachments,
						);
						store.draft.pastedBlocks = mergePastedBlocks(
							store.draft.pastedBlocks,
							predDraft.pastedBlocks,
							'existing',
						);
						draftRevByRoom.set(head, ++draftRevSeq);
						prunedMergedDrafts = true;
					}
				} else if (!store.draftsByRoom[head]) {
					store.draftsByRoom[head] = predDraft;
					if (predRev !== undefined) savedDraftRevByRoom.set(head, predRev);
				} else {
					const existing = store.draftsByRoom[head];
					store.draftsByRoom[head] = {
						text: mergeDraftText(existing.text, predDraft.text),
						attachments: mergeAttachments(
							existing.attachments,
							predDraft.attachments,
						),
						pastedBlocks: mergePastedBlocks(
							existing.pastedBlocks,
							predDraft.pastedBlocks,
							'existing',
						),
					};
					savedDraftRevByRoom.set(head, ++draftRevSeq);
					prunedMergedDrafts = true;
				}
			}
			if (prunedMergedDrafts) {
				pruneUnusedHeldFiles();
				revokeUnusedPreviews();
			}
			for (const key of new Set([
				...prevRoomKeys,
				...toolRoom.values(),
				...Object.keys(store.activityByRoom),
				...Object.keys(store.draftsByRoom),
			])) {
				if (!live.has(key) && key !== store.activeKey) forgetRoom(key);
			}
			const openByRoom = new Map<string, Set<string>>();
			for (const r of store.rooms) {
				openByRoom.set(
					roomKey(r.room),
					new Set((r.questions ?? []).map((q) => q.id)),
				);
			}
			for (const key of Object.keys(store.pendingAnswerQuestionsByRoom)) {
				const open = openByRoom.get(key);
				if (!open || open.size === 0) {
					delete store.pendingAnswerQuestionsByRoom[key];
					continue;
				}
				const kept = store.pendingAnswerQuestionsByRoom[key].filter((entry) =>
					open.has(entry.id),
				);
				if (kept.length) {
					store.pendingAnswerQuestionsByRoom[key] = kept;
				} else {
					delete store.pendingAnswerQuestionsByRoom[key];
				}
			}
			if (store.activeKey && !store.switcher.busy) {
				const head = resolveLatestSuccessorKey(store.rooms, store.activeKey);
				if (head !== store.activeKey && store.roomRef(head)) {
					void store.rebindActiveRoom(store.activeKey, head);
				}
			}
		},

		watchRooms(intervalMs: number): () => void {
			const timer = setInterval(() => {
				void store.loadRooms().catch(() => undefined);
			}, intervalMs);
			return () => clearInterval(timer);
		},

		async reconcileActivitySnapshot(authoritative: boolean) {
			const startGen = activityGen;
			const events = await api.activitySnapshot?.().catch(() => null);
			if (!Array.isArray(events)) return;
			const inSnapshot = new Set<string>();
			for (const event of events) {
				const key = roomKey(event.room);
				inSnapshot.add(key);
				if ((activityRoomGen.get(key) ?? 0) > startGen) continue;
				store.ingestActivity(event);
			}
			if (authoritative) {
				for (const key of Object.keys(store.activityByRoom)) {
					if (inSnapshot.has(key)) continue;
					if ((activityRoomGen.get(key) ?? 0) > startGen) continue;
					dropActivity(key);
				}
			}
		},

		async init(options?: {
			initialRoomKey?: string | null;
			lockedRoomKey?: string | null;
			persistPlace?: boolean;
		}) {
			if (options?.persistPlace !== undefined) {
				persistPlace = options.persistPlace;
			}
			lockedRoomKey = options?.lockedRoomKey?.trim() || null;
			await api.onActivity((event) => {
				activityRoomGen.set(roomKey(event.room), ++activityGen);
				store.ingestActivity(event);
			});
			await store.loadRooms();
			await store.reconcileActivitySnapshot(false);
			await store.loadCaps();
			await api.onMessage((message) =>
				store.ingest(
					isOwnerTurn(message) ? message : { ...message, fresh: true },
				),
			);
			await api.onReceipt?.((receipt) => store.ingestReceipt(receipt));
			if (lockedRoomKey) {
				const bound = store.rooms.find(
					(r) => roomKey(r.room) === lockedRoomKey,
				);
				if (bound && !store.activeKey) await store.select(roomKey(bound.room));
				return;
			}
			const first = store.rooms[0];
			const requested = options?.initialRoomKey?.trim() || null;
			const last = persistPlace
				? readPlace(MANAGER_PLACE_KEY, (v) =>
						typeof v === 'string' ? v : null,
					)
				: null;
			const start =
				(requested
					? store.rooms.find((r) => roomKey(r.room) === requested)
					: undefined) ??
				(last
					? store.rooms.find((r) => roomKey(r.room) === last)
					: undefined) ??
				first;
			if (start && !store.activeKey) await store.select(roomKey(start.room));
		},

		async loadCaps() {
			let caps: string[] = [];
			let state: string | null = null;
			try {
				if (api.status) {
					const status = await api.status();
					caps = status.caps;
					state = status.state;
				} else {
					caps = (await api.caps?.()) ?? [];
				}
			} catch {
				caps = [];
			}
			store.runnerState = state;
			store.mention.supported = mentionSupported(caps);
			store.blobSupported = caps.includes(BLOB_CAP);
			if (!store.mention.supported) store.closeMention();
		},

		async refreshActive() {
			await store.loadRooms().catch(() => undefined);
			await store.reconcileActivitySnapshot(true);
			await store.loadCaps();
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			if (!key || !room) return;
			if (room.kind === 'plugin') {
				const epoch = pluginRoomEpoch.get(key);
				if (
					epoch === undefined ||
					!pluginBridge ||
					!room.plugin_id ||
					!room.provider_id ||
					!room.external_room_id
				)
					return;
				try {
					const res = await pluginBridge.getHistory(
						room.plugin_id,
						room.provider_id,
						room.external_room_id,
						{ limit: PAGE },
					);
					if (pluginRoomEpoch.get(key) !== epoch) return;
					const mapped = res.messages.map((m) =>
						pluginMessageToChatMessage(room, m),
					);
					store.messagesByRoom[key] = merge(
						store.messagesByRoom[key] ?? [],
						mapped,
					);
				} catch (e) {
					if (pluginRoomEpoch.get(key) === epoch) store.error = errorText(e);
				}
				return;
			}
			try {
				const page = await api.history({ room, limit: PAGE });
				predHistoryLoaded.add(key);
				store.messagesByRoom[key] = merge(
					store.messagesByRoom[key] ?? [],
					page,
				);
			} catch (e) {
				store.error = errorText(e);
			}
		},

		timelineMessages(key: string | null): ChatMessage[] {
			return stitchHandoffTimeline(
				store.rooms,
				store.messagesByRoom,
				key,
				store.olderExhaustedByRoom,
			);
		},

		async loadPredecessorHistory(key: string) {
			const chain = handoffChain(store.rooms, key);
			if (chain.length <= 1) return;
			for (let i = chain.length - 1; i > 0; i--) {
				const curKey = roomKey(chain[i].room);
				if (!store.olderExhaustedByRoom[curKey]) break;
				const pred = chain[i - 1];
				const pk = roomKey(pred.room);
				if (predHistoryLoaded.has(pk)) continue;
				try {
					const page = await api.history({ room: pred.room, limit: PAGE });
					predHistoryLoaded.add(pk);
					store.messagesByRoom[pk] = merge(
						store.messagesByRoom[pk] ?? [],
						page,
					);
					if (page.length < PAGE) store.olderExhaustedByRoom[pk] = true;
				} catch {
					break;
				}
			}
		},

		async rebindActiveRoom(oldKey: string, nextKey: string) {
			if (lockedRoomKey && nextKey !== lockedRoomKey) return;
			if (store.activeKey !== oldKey || oldKey === nextKey) return;
			const room = store.roomRef(nextKey);
			if (!room) return;
			store.activeKey = nextKey;
			if (persistPlace) writePlace(MANAGER_PLACE_KEY, nextKey);
			const oldRev = draftRevByRoom.get(oldKey);
			if (oldRev !== undefined) draftRevByRoom.set(nextKey, oldRev);
			draftRevByRoom.delete(oldKey);
			delete store.draftsByRoom[oldKey];
			savedDraftRevByRoom.delete(oldKey);
			if (store.draftsByRoom[nextKey]) {
				const pristine =
					!store.draft.text &&
					!store.draft.attachments.length &&
					!store.draft.pastedBlocks.length &&
					!store.replyTo &&
					!store.selectedQuotes.length &&
					!store.pendingReplies.some((r) => r.roomKey === oldKey);
				if (pristine) {
					restoreRoomDraft(nextKey);
				} else {
					const savedNext = store.draftsByRoom[nextKey];
					delete store.draftsByRoom[nextKey];
					savedDraftRevByRoom.delete(nextKey);
					draftText.value = mergeDraftText(draftText.value, savedNext.text);
					trackedDraft = draftText.value;
					store.draft.attachments = mergeAttachments(
						store.draft.attachments,
						savedNext.attachments,
					);
					store.draft.pastedBlocks = mergePastedBlocks(
						store.draft.pastedBlocks,
						savedNext.pastedBlocks,
						'existing',
					);
					draftRevByRoom.set(nextKey, ++draftRevSeq);
					pruneUnusedHeldFiles();
					revokeUnusedPreviews();
				}
			}
			for (const item of store.pendingReplies) {
				if (item.roomKey === oldKey) item.roomKey = nextKey;
			}
			for (const q of store.selectedQuotes) {
				if (q.roomKey === oldKey) q.roomKey = nextKey;
			}
			if (store.control.key !== nextKey) {
				store.control.open = null;
				store.control.error = '';
				store.control.stillRunning = false;
			}
			store.queuedIds = [];
			store.queuedWhy = {};
			postSendPolls = 0;
			stopQueuePoll();
			void store.refreshQueued();
			for (const seg of handoffChain(store.rooms, nextKey)) {
				delete store.unreadByRoom[roomKey(seg.room)];
			}
			store.unreadByRoom[nextKey] = 0;
			try {
				const page = await api.history({ room, limit: PAGE });
				predHistoryLoaded.add(nextKey);
				store.messagesByRoom[nextKey] = merge(
					store.messagesByRoom[nextKey] ?? [],
					page,
				);
				if (page.length < PAGE && handoffChain(store.rooms, nextKey).length > 1)
					store.olderExhaustedByRoom[nextKey] = true;
				await store.loadPredecessorHistory(nextKey);
				for (const seg of handoffChain(store.rooms, nextKey)) {
					delete store.unreadByRoom[roomKey(seg.room)];
				}
				store.unreadByRoom[nextKey] = 0;
			} catch (e) {
				store.error = errorText(e);
			}
		},

		async select(rawKey: string) {
			if (lockedRoomKey && rawKey !== lockedRoomKey) return;
			const key = lockedRoomKey
				? rawKey
				: resolveLatestSuccessorKey(store.rooms, rawKey);
			const room = store.roomRef(key);
			if (!room) return;
			const prevKey = store.activeKey;
			const switching = prevKey !== key;
			if (switching) {
				if (store.selectedQuotes.length) {
					draftText.value = removeAllAutoQuotes(
						draftText.value,
						store.selectedQuotes,
					);
					trackedDraft = draftText.value;
					store.selectedQuotes = [];
				}
				store.replyTo = null;
				const saveKey = prevKey
					? resolveLatestSuccessorKey(store.rooms, prevKey)
					: null;
				if (saveKey && store.roomRef(saveKey)) {
					if (prevKey && saveKey !== prevKey) {
						for (const item of store.pendingReplies) {
							if (item.roomKey === prevKey) item.roomKey = saveKey;
						}
						const prevRev = draftRevByRoom.get(prevKey);
						if (prevRev !== undefined && !draftRevByRoom.has(saveKey)) {
							draftRevByRoom.set(saveKey, prevRev);
						}
						draftRevByRoom.delete(prevKey);
					}
					saveRoomDraft(saveKey);
				} else if (prevKey) {
					draftRevByRoom.delete(prevKey);
					delete store.draftsByRoom[prevKey];
					savedDraftRevByRoom.delete(prevKey);
				}
			}
			store.activeKey = key;
			if (persistPlace) writePlace(MANAGER_PLACE_KEY, key);
			if (switching) {
				if (rawKey !== key && store.draftsByRoom[rawKey]) {
					const rawDraft = store.draftsByRoom[rawKey];
					const rawRev = savedDraftRevByRoom.get(rawKey);
					delete store.draftsByRoom[rawKey];
					savedDraftRevByRoom.delete(rawKey);
					if (!store.draftsByRoom[key]) {
						store.draftsByRoom[key] = rawDraft;
						if (rawRev !== undefined) savedDraftRevByRoom.set(key, rawRev);
					} else {
						const existing = store.draftsByRoom[key];
						store.draftsByRoom[key] = {
							text: mergeDraftText(existing.text, rawDraft.text),
							attachments: mergeAttachments(
								existing.attachments,
								rawDraft.attachments,
							),
							pastedBlocks: mergePastedBlocks(
								existing.pastedBlocks,
								rawDraft.pastedBlocks,
								'existing',
							),
						};
						savedDraftRevByRoom.set(key, ++draftRevSeq);
					}
				}
				restoreRoomDraft(key);
				store.draftEpoch += 1;
				store.slash.picked = null;
				store.mention.picked = null;
				store.closeMention();
				store.closeSlash();
				pruneUnusedHeldFiles();
				revokeUnusedPreviews();
			}
			if (store.control.key !== key) {
				store.control.open = null;
				store.control.error = '';
				store.control.stillRunning = false;
			}
			store.queuedIds = [];
			store.queuedWhy = {};
			postSendPolls = 0;
			stopQueuePoll();
			if (room.kind === 'plugin') {
				const epoch = pluginRoomEpoch.get(key);
				store.unreadByRoom[key] = 0;
				if (
					epoch === undefined ||
					!pluginBridge ||
					!room.plugin_id ||
					!room.provider_id ||
					!room.external_room_id
				)
					return;
				try {
					const res = await pluginBridge.getHistory(
						room.plugin_id,
						room.provider_id,
						room.external_room_id,
						{ limit: PAGE },
					);
					if (pluginRoomEpoch.get(key) !== epoch) return;
					const mapped = res.messages.map((m) =>
						pluginMessageToChatMessage(room, m),
					);
					store.messagesByRoom[key] = merge(
						store.messagesByRoom[key] ?? [],
						mapped,
					);
					if (store.activeKey === key) store.unreadByRoom[key] = 0;
				} catch (e) {
					if (pluginRoomEpoch.get(key) === epoch) store.error = errorText(e);
				}
				return;
			}
			void store.refreshQueued();
			for (const seg of handoffChain(store.rooms, key)) {
				delete store.unreadByRoom[roomKey(seg.room)];
			}
			store.unreadByRoom[key] = 0;
			try {
				const page = await api.history({ room, limit: PAGE });
				predHistoryLoaded.add(key);
				store.messagesByRoom[key] = merge(
					store.messagesByRoom[key] ?? [],
					page,
				);
				if (page.length < PAGE && handoffChain(store.rooms, key).length > 1)
					store.olderExhaustedByRoom[key] = true;
				await store.loadPredecessorHistory(key);
				for (const seg of handoffChain(store.rooms, key)) {
					delete store.unreadByRoom[roomKey(seg.room)];
				}
				store.unreadByRoom[key] = 0;
			} catch (e) {
				store.error = errorText(e);
			}
		},

		async loadOlder(): Promise<boolean | null> {
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			if (!key || !room) return false;
			if (room.kind === 'plugin') {
				const epoch = pluginRoomEpoch.get(key);
				if (
					epoch === undefined ||
					!pluginBridge ||
					!room.plugin_id ||
					!room.provider_id ||
					!room.external_room_id
				)
					return false;
				const current = store.messagesByRoom[key] ?? [];
				const first = current[0];
				if (!first) return false;
				try {
					const res = await pluginBridge.getHistory(
						room.plugin_id,
						room.provider_id,
						room.external_room_id,
						{ beforeId: first.id, limit: PAGE },
					);
					if (pluginRoomEpoch.get(key) !== epoch) return false;
					const mapped = res.messages.map((m) =>
						pluginMessageToChatMessage(room, m),
					);
					const latest = store.messagesByRoom[key] ?? [];
					const next = merge(latest, mapped);
					store.messagesByRoom[key] = next;
					return next.length > latest.length;
				} catch (e) {
					if (pluginRoomEpoch.get(key) === epoch) store.error = errorText(e);
					return null;
				}
			}
			const chain = handoffChain(store.rooms, key);
			const segments =
				chain.length > 0
					? chain.map((info) => ({
							segKey: roomKey(info.room),
							segRoom: info.room,
						}))
					: [{ segKey: key, segRoom: room }];
			for (let i = segments.length - 1; i >= 0; i--) {
				const { segKey, segRoom } = segments[i];
				if (i > 0 && store.olderExhaustedByRoom[segKey]) continue;
				const list = store.messagesByRoom[segKey] ?? [];
				const first = list[0];
				const needsInitialPage =
					segments.length > 1 && !predHistoryLoaded.has(segKey);
				if (i === 0 && !first && !needsInitialPage) return false;
				try {
					const page =
						!needsInitialPage && first
							? await api.history({
									room: segRoom,
									before: first.id,
									limit: PAGE,
								})
							: await api.history({ room: segRoom, limit: PAGE });
					if (needsInitialPage) predHistoryLoaded.add(segKey);
					const current = store.messagesByRoom[segKey] ?? [];
					const next = merge(current, page);
					const grew = next.length > current.length;
					store.messagesByRoom[segKey] = next;
					if (i > 0 && (page.length < PAGE || !grew)) {
						store.olderExhaustedByRoom[segKey] = true;
						await store.loadPredecessorHistory(key);
						return true;
					}
					return grew;
				} catch (e) {
					store.error = errorText(e);
					return null;
				}
			}
			return false;
		},

		setReply(message: ChatMessage | null) {
			const hadQuotes = store.selectedQuotes.length > 0;
			if (hadQuotes) {
				draftText.value = removeAllAutoQuotes(
					draftText.value,
					store.selectedQuotes,
				);
				trackedDraft = draftText.value;
				store.selectedQuotes = [];
			}
			if (hadQuotes || store.replyTo !== message) {
				bumpActiveDraftRev();
			}
			store.replyTo = message;
		},

		quoteSelection(selection: MessageSelection) {
			const key = store.activeKey;
			if (
				!key ||
				selection.roomKey !== key ||
				!canQuoteMessageId(selection.messageId)
			)
				return;
			const source = store
				.timelineMessages(key)
				.find((m) => m.id === selection.messageId);
			if (!source || source.kind !== 'text') return;
			const block = quoteBlock(selection.text, source.id);
			if (!block) return;
			const appended = appendAutoQuote(store.draft.text, block);
			if (appended === null) {
				store.error = 'Shorten your message before adding this quote.';
				return;
			}
			store.error = null;
			store.draft.text = appended.next;
			trackedDraft = appended.next;
			store.replyTo = source;
			store.selectedQuotes.push({
				id: `q_${++quoteSeq}`,
				sourceId: source.id,
				roomKey: key,
				preview: selection.text.trim().slice(0, 200),
				block,
				prefix: appended.prefix,
				start: appended.start,
				source,
			});
		},

		removeQuote(id: string) {
			const index = store.selectedQuotes.findIndex((q) => q.id === id);
			if (index === -1) return;
			const removed = removeAutoQuote(
				store.draft.text,
				store.selectedQuotes,
				index,
			);
			store.draft.text = removed.next;
			trackedDraft = removed.next;
			store.selectedQuotes = removed.quotes;
			if (store.selectedQuotes.length === 0) {
				store.replyTo = null;
			} else if (
				!store.replyTo ||
				!store.selectedQuotes.some((q) => q.sourceId === store.replyTo?.id)
			) {
				store.replyTo =
					store.selectedQuotes[store.selectedQuotes.length - 1].source;
			}
		},

		addPendingReply(input: NewPendingReply): PendingReply | null {
			return insertPendingReply(input, true);
		},

		updatePendingReply(id: string, comment: string) {
			const target = store.pendingReplies.find((r) => r.id === id);
			if (!target) return;
			target.comment = comment.trim();
			if (target.roomKey === store.activeKey) bumpActiveDraftRev();
		},

		removePendingReply(id: string) {
			const index = store.pendingReplies.findIndex((r) => r.id === id);
			if (index === -1) return;
			const [removed] = store.pendingReplies.splice(index, 1);
			if (removed?.roomKey === store.activeKey) bumpActiveDraftRev();
			if (
				removed?.kind === 'message' &&
				store.replyTo?.id === removed.messageId &&
				!store.selectedQuotes.some((q) => q.sourceId === removed.messageId) &&
				!store.pendingReplies.some(
					(r) => r.kind === 'message' && r.messageId === removed.messageId,
				)
			) {
				const nextMsg = [...store.pendingReplies]
					.reverse()
					.find(
						(r) =>
							r.roomKey === store.activeKey && r.kind === 'message' && r.source,
					);
				const fallbackQuote = [...store.selectedQuotes]
					.reverse()
					.find((q) => q.roomKey === store.activeKey);
				store.replyTo = nextMsg?.source ?? fallbackQuote?.source ?? null;
			}
		},

		clearPendingReplies() {
			const key = store.activeKey;
			if (!key) return;
			const next = store.pendingReplies.filter((r) => r.roomKey !== key);
			if (next.length !== store.pendingReplies.length) {
				store.pendingReplies = next;
				bumpActiveDraftRev();
			}
			if (store.selectedQuotes.length === 0) {
				store.replyTo = null;
			}
		},

		async sendImmediateReply(input: NewPendingReply): Promise<boolean> {
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			if (!key || !room || room.kind === 'plugin' || input.roomKey !== key)
				return false;
			if (input.kind === 'message') {
				if (!input.messageId || !canQuoteMessageId(input.messageId)) {
					return false;
				}
			} else if (!input.artifactName) {
				return false;
			}
			const item = buildPendingReply('immediate', input);
			const body = serializeReplyItem(item).trimEnd();
			if (!body) return false;
			const replyTo =
				item.kind === 'message' &&
				item.messageId &&
				canQuoteMessageId(item.messageId)
					? item.messageId
					: undefined;
			const delivered = await deliver({
				key,
				room,
				text: '',
				body,
				attachments: [],
				replyTo,
				fromDraft: false,
			});
			if (!delivered) {
				insertPendingReply(input, false);
				return false;
			}
			return true;
		},

		async sendTextToRoom(key: string, text: string): Promise<boolean> {
			const room = store.roomRef(key);
			const body = text.trim();
			if (!room || room.kind === 'plugin' || !body) return false;
			return deliver({
				key,
				room,
				text: '',
				body,
				attachments: [],
				fromDraft: false,
			});
		},

		addAttachment(file: FileLike) {
			if (store.draft.attachments.length >= MAX_ATTACHMENTS) {
				store.error = `At most ${MAX_ATTACHMENTS} attachments per message`;
				return;
			}
			if (file.size > MAX_FILE_BYTES) {
				store.error = `${file.name} is larger than 25 MiB`;
				return;
			}
			if (file.blob && file.size === 0) {
				store.error = `${file.name} is empty`;
				return;
			}
			const remoteLimit =
				store.activeKey && !store.originLocal(store.activeKey)
					? remoteFilesRefusal([...store.draft.attachments, file])
					: null;
			if (remoteLimit) {
				store.error = remoteLimit;
				return;
			}
			store.error = null;
			if (file.blob) heldFiles.set(file.sha256, file.blob);
			if (
				file.previewable &&
				file.blob &&
				!store.attachmentPreviews[file.sha256] &&
				typeof URL !== 'undefined' &&
				typeof URL.createObjectURL === 'function'
			) {
				store.attachmentPreviews[file.sha256] = URL.createObjectURL(file.blob);
			}
			store.draft.attachments.push({
				name: file.name,
				mime: file.type,
				size: file.size,
				sha256: file.sha256,
			});
			bumpActiveDraftRev();
		},

		removeAttachment(index: number) {
			store.draft.attachments.splice(index, 1);
			bumpActiveDraftRev();
			pruneUnusedHeldFiles();
			revokeUnusedPreviews();
		},

		addPastedBlock(text: string): PastedBlock | null {
			if (!text || text.trim().length === 0) return null;
			const block = createPastedBlock(text);
			store.draft.pastedBlocks = [...store.draft.pastedBlocks, block];
			bumpActiveDraftRev();
			return block;
		},

		updatePastedBlock(id: string, text: string) {
			const normalized = normalizePastedText(text);
			if (normalized.trim().length === 0) {
				store.removePastedBlock(id);
				return;
			}
			const idx = store.draft.pastedBlocks.findIndex((b) => b.id === id);
			if (idx < 0) return;
			const next = [...store.draft.pastedBlocks];
			next[idx] = { ...next[idx], text: normalized };
			store.draft.pastedBlocks = next;
			bumpActiveDraftRev();
		},

		removePastedBlock(id: string) {
			const next = store.draft.pastedBlocks.filter((b) => b.id !== id);
			if (next.length === store.draft.pastedBlocks.length) return;
			store.draft.pastedBlocks = next;
			bumpActiveDraftRev();
		},

		clearAttachmentPreviews() {
			revokeAllPreviews();
		},

		async setEffort(request: {
			room: RoomRef;
			model: string;
			current: string;
			target: string;
		}) {
			const key = roomKey(request.room);
			if (store.effortPendingByRoom[key]) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (
				request.room.kind !== 'session' ||
				info?.agent !== 'codex' ||
				info.model !== request.model ||
				info.effort !== request.current ||
				!info.effort_options?.includes(request.target)
			) {
				store.error = 'This session or its effort changed. Refresh and retry.';
				return;
			}
			if (request.target === request.current) return;
			const text = `/effort ${request.model} ${request.current} ${request.target}`;
			store.effortPendingByRoom[key] = true;
			try {
				await deliver({
					key,
					room: request.room,
					text,
					body: text,
					attachments: [],
					fromDraft: false,
				});
			} finally {
				delete store.effortPendingByRoom[key];
			}
		},

		async submitTerminalDraft(room: RoomRef) {
			const key = roomKey(room);
			if (store.terminalDraftBusyByRoom[key]) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			const draft = info?.terminal_draft;
			if (!info || !draft || info.local !== true || !api.submitDraft) return;
			store.terminalDraftBusyByRoom[key] = true;
			try {
				await api.submitDraft(room, draft.fingerprint);
				store.error = null;
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.terminalDraftBusyByRoom[key];
			}
			await store.loadRooms().catch(() => undefined);
			await store.refreshQueued().catch(() => undefined);
		},

		async pullTerminalDraft(room: RoomRef) {
			const key = roomKey(room);
			if (store.terminalDraftBusyByRoom[key]) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			const draft = info?.terminal_draft;
			if (!info || !draft) return;
			const existing = store.draft.text;
			store.draft.text = existing ? `${existing}\n${draft.text}` : draft.text;
			trackedDraft = store.draft.text;
			store.syncPendingAnswerQuestions(key, store.draft.text);
			const knownIdle = info.state === 'waiting' || info.state === 'idle';
			const canAutoClear =
				info.local === true &&
				draft.clearable === true &&
				!draft.truncated &&
				knownIdle &&
				!!api.clearDraft;
			if (!canAutoClear) return;
			store.terminalDraftBusyByRoom[key] = true;
			try {
				await api.clearDraft!(room, draft.fingerprint);
				store.error = null;
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.terminalDraftBusyByRoom[key];
			}
			await store.loadRooms().catch(() => undefined);
		},

		async resolveDialog(
			room: RoomRef,
			dialogId: string,
			optionIndex?: number,
			cancel?: boolean,
		) {
			const key = roomKey(room);
			if (store.dialogBusyByRoom[key] || !api.resolveDialog) return;
			store.dialogBusyByRoom[key] = true;
			delete store.dialogErrorByRoom[key];
			try {
				await api.resolveDialog(
					room,
					dialogId,
					cancel ? null : (optionIndex ?? null),
					cancel ? true : null,
				);
			} catch (e) {
				store.dialogErrorByRoom[key] = errorText(e);
			} finally {
				delete store.dialogBusyByRoom[key];
			}
			await store.loadRooms().catch(() => undefined);
		},

		syncPendingAnswerQuestions(key: string, text: string) {
			const list = store.pendingAnswerQuestionsByRoom[key];
			if (!list?.length) return;
			const kept = list.filter((entry) => text.includes(entry.quoteBlock));
			if (kept.length) {
				store.pendingAnswerQuestionsByRoom[key] = kept;
			} else {
				delete store.pendingAnswerQuestionsByRoom[key];
			}
		},

		answerQuestion(room: RoomRef, question: OpenQuestion) {
			const key = roomKey(room);
			if (store.activeKey !== key) return;
			const cleaned = question.text.replace(/\s+/g, ' ').trim();
			if (!cleaned) return;
			const quote = `> ${cleaned}`;
			const existing = store.draft.text;
			if (!existing.includes(quote)) {
				store.draft.text = existing.trim()
					? `${existing.trimEnd()}\n\n${quote}\n\n`
					: `${quote}\n\n`;
				trackedDraft = store.draft.text;
			}
			const list = store.pendingAnswerQuestionsByRoom[key] ?? [];
			const next = list.filter((entry) => entry.id !== question.id);
			next.push({ id: question.id, quoteBlock: quote });
			store.pendingAnswerQuestionsByRoom[key] = next;
		},

		async dismissQuestion(room: RoomRef, questionId: string) {
			const key = roomKey(room);
			if (store.questionsBusyByRoom[key]) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			const allowed =
				info && (info.local === true || info.can_dismiss_questions === true);
			if (!allowed || !api.dismissQuestion) return;
			store.questionsBusyByRoom[key] = true;
			try {
				await api.dismissQuestion(room, questionId);
				store.error = null;
				if (info.questions) {
					info.questions = info.questions.filter((q) => q.id !== questionId);
				}
				const pending = store.pendingAnswerQuestionsByRoom[key];
				if (pending) {
					const kept = pending.filter((entry) => entry.id !== questionId);
					if (kept.length) {
						store.pendingAnswerQuestionsByRoom[key] = kept;
					} else {
						delete store.pendingAnswerQuestionsByRoom[key];
					}
				}
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.questionsBusyByRoom[key];
			}
			await store.loadRooms().catch(() => undefined);
		},

		async dismissAllQuestions(room: RoomRef) {
			const key = roomKey(room);
			if (store.questionsBusyByRoom[key]) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			const allowed =
				info && (info.local === true || info.can_dismiss_questions === true);
			if (!allowed || !api.dismissAllQuestions) return;
			store.questionsBusyByRoom[key] = true;
			try {
				await api.dismissAllQuestions(room);
				store.error = null;
				info.questions = [];
				delete store.pendingAnswerQuestionsByRoom[key];
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.questionsBusyByRoom[key];
			}
			await store.loadRooms().catch(() => undefined);
		},

		async send() {
			const key = store.activeKey;
			const room = key && store.roomRef(key);
			const text = store.draft.text;
			const pastedBlocks = store.draft.pastedBlocks.map((b) => ({ ...b }));
			const roomPendingReplies = store.pendingReplies.filter(
				(r) => r.roomKey === key,
			);
			if (!key || !room) return;
			if (
				!text.trim() &&
				pastedBlocks.length === 0 &&
				!store.draft.attachments.length &&
				roomPendingReplies.length === 0
			) {
				return;
			}
			const combinedText = combineMessageWithPastedBlocks(text, pastedBlocks);
			let body =
				roomPendingReplies.length > 0
					? serializeRepliesAndBody(roomPendingReplies, combinedText)
					: combinedText;
			const scopedReplyTo =
				store.replyTo && roomKey(store.replyTo.room) === key
					? store.replyTo
					: null;
			const replyToId = primaryReplyToId(roomPendingReplies, scopedReplyTo);
			if (room.kind === 'plugin') {
				const info = store.rooms.find((r) => roomKey(r.room) === key);
				if (
					!info ||
					info.can_send !== true ||
					info.read_only === true ||
					!pluginBridge ||
					!room.plugin_id ||
					!room.provider_id ||
					!room.external_room_id
				) {
					store.error = 'This chat is read-only';
					return;
				}
				if (new TextEncoder().encode(body).length > MAX_BODY_BYTES) {
					store.error = 'Message is larger than 64 KiB';
					return;
				}
				const epoch = pluginRoomEpoch.get(key);
				if (epoch === undefined) {
					store.error = 'This chat is no longer available';
					return;
				}
				const startDraftEpoch = store.draftEpoch;
				const startDraftRev = draftRevByRoom.get(key) ?? 0;
				try {
					const res = await pluginBridge.sendMessage(
						room.plugin_id,
						room.provider_id,
						room.external_room_id,
						{ text: body, ...(replyToId ? { replyToId } : {}) },
					);
					if (pluginRoomEpoch.get(key) !== epoch) return;
					const sent = pluginMessageToChatMessage(room, res.message);
					store.messagesByRoom[key] = merge(store.messagesByRoom[key] ?? [], [
						sent,
					]);
					info.last = sent;
					if (
						store.activeKey === key &&
						store.draftEpoch === startDraftEpoch &&
						(draftRevByRoom.get(key) ?? 0) === startDraftRev
					) {
						draftText.value = '';
						trackedDraft = '';
						store.draft.pastedBlocks = [];
						store.replyTo = null;
						store.selectedQuotes = [];
					}
					store.pendingReplies = store.pendingReplies.filter(
						(r) => r.roomKey !== key,
					);
					if (store.activeKey === key) store.error = null;
				} catch (e) {
					if (pluginRoomEpoch.get(key) === epoch && store.activeKey === key)
						store.error = errorText(e);
				}
				return;
			}
			let mention: MentionReq | undefined;
			const picked = store.mention.picked;
			const rest = picked ? stripMention(text, picked.handle) : null;
			if (picked && rest !== null) {
				if (!store.mention.supported || !store.originLocal(key)) {
					store.error = 'Mentions are not available in this chat';
					return;
				}
				if (!picked.ok) {
					store.error = picked.reason ?? 'This chat cannot be mentioned';
					return;
				}
				const combinedRest = combineMessageWithPastedBlocks(rest, pastedBlocks);
				if (combinedRest.trim() === '') {
					store.error = 'Write a question after the @name';
					return;
				}
				body =
					roomPendingReplies.length > 0
						? serializeRepliesAndBody(roomPendingReplies, combinedRest)
						: combinedRest;
				mention = { target: picked.room, confirmed_risky: picked.risky };
				if (picked.risky) {
					store.mention.confirm = {
						kind: 'send',
						key,
						room,
						text,
						body,
						target: picked,
						attachments: [...store.draft.attachments],
						pastedBlocks,
						replyTo: replyToId,
					};
					return;
				}
			}
			await deliver({
				key,
				room,
				text,
				body,
				mention,
				attachments: [...store.draft.attachments],
				pastedBlocks,
				replyTo: replyToId,
			});
		},

		originLocal(key: string | null): boolean {
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			return !!info && info.local !== false;
		},

		closeMention() {
			store.mention.open = false;
			store.mention.items = [];
			store.mention.index = 0;
		},

		updateMention(text: string, key: string): boolean {
			const query = mentionQuery(text);
			const picked = store.mention.picked;
			if (
				query === null ||
				!store.mention.supported ||
				!store.originLocal(key) ||
				(picked && stripMention(text, picked.handle) !== null)
			) {
				store.closeMention();
				return false;
			}
			const items = mentionCandidates(store.rooms, key, query);
			store.mention.items = items;
			store.mention.index = firstEnabled(items);
			store.mention.open = items.length > 0;
			return true;
		},

		moveMention(step: 1 | -1) {
			const m = store.mention;
			if (!m.items.length) return;
			m.index = nextEnabled(m.items, m.index, step);
		},

		pickMention(
			item: MentionItem | undefined = store.mention.items[store.mention.index],
		) {
			if (!item || !item.ok) return;
			store.draft.text = mentionHandleText(item);
			store.mention.picked = item;
			store.closeMention();
		},

		confirmMention() {
			const pending = store.mention.confirm;
			store.mention.confirm = null;
			if (!pending) return;
			if (pending.kind === 'inject') {
				void store.runInject(pending.message, true);
				return;
			}
			const info = store.roomInfo(pending.target.room);
			const unchanged =
				store.activeKey === pending.key &&
				store.draft.text === pending.text &&
				store.mention.picked?.key === pending.target.key &&
				store.replyTo?.id === pending.replyTo &&
				JSON.stringify(store.draft.attachments) ===
					JSON.stringify(pending.attachments) &&
				samePastedBlocks(store.draft.pastedBlocks, pending.pastedBlocks) &&
				store.mention.supported &&
				store.originLocal(pending.key) &&
				info?.mention?.ok === true &&
				info.mention.risky === true;
			if (!unchanged) {
				store.error = 'The message changed. Send it again.';
				return;
			}
			void deliver({
				key: pending.key,
				room: pending.room,
				text: pending.text,
				body: pending.body,
				mention: { target: pending.target.room, confirmed_risky: true },
				attachments: pending.attachments,
				pastedBlocks: pending.pastedBlocks,
				replyTo: pending.replyTo,
			});
		},

		cancelMention() {
			store.mention.confirm = null;
		},

		requestInject(message: ChatMessage) {
			const gate = injectGate(
				store.roomInfo(message.room),
				message,
				store.mention.supported,
			);
			if (!gate.show) return;
			if (gate.refused) {
				store.error = 'Not available for unrestricted sessions yet';
				return;
			}
			if (gate.confirm) {
				store.mention.confirm = { kind: 'inject', message };
				return;
			}
			void store.runInject(message, false);
		},

		async runInject(message: ChatMessage, confirmed: boolean) {
			const id = message.mention?.id;
			const gate = injectGate(
				store.roomInfo(message.room),
				message,
				store.mention.supported,
			);
			if (!id || !api.mentionInject || !gate.show || gate.refused) return;
			if (store.mention.injecting[id]) return;
			store.mention.injecting[id] = true;
			try {
				await api.mentionInject(message.room, id, confirmed);
				store.mention.injected[id] = true;
				store.error = null;
			} catch (e) {
				store.error = errorText(e);
			} finally {
				delete store.mention.injecting[id];
			}
		},

		roomInfo(room: RoomRef): RoomInfo | undefined {
			const key = roomKey(room);
			return store.rooms.find((r) => roomKey(r.room) === key);
		},

		closeSlash() {
			store.slash.open = false;
			store.slash.query = '';
			store.slash.items = [];
			store.slash.index = 0;
		},

		async onInput(text: string) {
			const prevDraft = trackedDraft;
			store.draft.text = text;
			trackedDraft = text;
			if (store.selectedQuotes.length) {
				const remaining = syncAutoQuotes(prevDraft, text, store.selectedQuotes);
				const changed = remaining.length !== store.selectedQuotes.length;
				store.selectedQuotes = remaining;
				if (changed) {
					if (remaining.length === 0) {
						store.replyTo = null;
					} else if (
						!store.replyTo ||
						!remaining.some((q) => q.sourceId === store.replyTo?.id)
					) {
						store.replyTo = remaining[remaining.length - 1].source;
					}
				}
			}
			const key = store.activeKey;
			if (key) {
				store.syncPendingAnswerQuestions(key, text);
			}
			const room = key && store.roomRef(key);
			if (room && room.kind === 'plugin') {
				store.closeMention();
				store.closeSlash();
				return;
			}
			const picked = store.mention.picked;
			if (picked && stripMention(text, picked.handle) === null) {
				store.mention.picked = null;
			}
			if (key && room && store.updateMention(text, key)) {
				store.closeSlash();
				return;
			}
			if (!key || !room || !/^\/\S*$/.test(text)) {
				store.closeSlash();
				return;
			}
			let commands = commandCache.get(key);
			if (!commands) {
				try {
					commands = await api.commands(room);
					commandCache.set(key, commands);
				} catch {
					store.closeSlash();
					return;
				}
			}
			if (store.draft.text !== text || store.activeKey !== key) return;
			const query = text.slice(1);
			const items = commands.filter((c) => slashName(c).startsWith(query));
			store.slash.query = query;
			store.slash.items = items;
			store.slash.index = 0;
			store.slash.open = items.length > 0;
		},

		moveSlash(step: 1 | -1) {
			const n = store.slash.items.length;
			if (!n) return;
			store.slash.index = (store.slash.index + step + n) % n;
		},

		pickSlash() {
			const command = store.slash.items[store.slash.index];
			if (!command) return;
			store.draft.text = `/${slashName(command)} `;
			store.closeSlash();
			store.slash.picked = command;
		},

		openSearch(scopeKey?: string) {
			store.search.open = true;
			store.search.scopeKey = scopeKey ?? null;
		},

		closeSearch() {
			searchSeq++;
			store.search.open = false;
			store.search.text = '';
			store.search.scopeKey = null;
			store.search.hits = [];
		},

		async runSearch(text: string) {
			const seq = ++searchSeq;
			store.search.text = text;
			if (!text.trim()) {
				store.search.hits = [];
				return;
			}
			const scope = store.search.scopeKey;
			const room = scope ? store.roomRef(scope) : null;
			if (room?.kind === 'plugin') {
				if (seq === searchSeq)
					store.search.hits = searchPluginMessages(text, scope);
				return;
			}
			try {
				const hits = await api.search(
					room ? { query: text, room } : { query: text },
				);
				if (seq === searchSeq) {
					store.search.hits = room
						? hits
						: [...hits, ...searchPluginMessages(text, null)].sort(
								(a, b) => b.ts_ms - a.ts_ms,
							);
				}
			} catch (e) {
				if (seq === searchSeq) store.error = errorText(e);
			}
		},

		async setTab(tab: PanelTab) {
			store.panel.tab = tab;
			if (tab === 'audit' && !store.panel.auditLoaded) await store.loadAudit();
			if (tab === 'alarms') await store.loadAlarms();
		},

		async loadAudit() {
			store.panel.auditLoading = true;
			try {
				store.panel.audit = await api.audit();
				store.panel.auditLoaded = true;
				store.panel.auditError = '';
			} catch (e) {
				store.panel.auditError = errorText(e);
			} finally {
				store.panel.auditLoading = false;
			}
		},

		async loadAlarms() {
			store.panel.alarmsLoading = true;
			try {
				store.panel.alarms = await loadAlarmHistory();
				store.panel.alarmsLoaded = true;
				store.panel.alarmsError = '';
			} catch (e) {
				store.panel.alarmsError = errorText(e);
			} finally {
				store.panel.alarmsLoading = false;
			}
		},

		async deleteAlarm(id: string) {
			try {
				store.panel.alarms = await deleteStoredAlarm(id);
				store.panel.alarmsError = '';
			} catch (e) {
				store.panel.alarmsError = errorText(e);
			}
		},

		async clearAllAlarms() {
			try {
				await clearStoredAlarms();
				store.panel.alarms = [];
				store.panel.alarmsError = '';
			} catch (e) {
				store.panel.alarmsError = errorText(e);
			}
		},

		async selectFromHierarchy(key: string) {
			store.panel.tab = 'session';
			await store.select(key);
		},

		openNewSession(machine?: string) {
			if (!store.newSession.hasDraft) {
				const saved = loadNewSessionDraft();
				if (saved) {
					store.newSession.form = { ...emptyForm(), ...saved.form };
					store.newSession.template = saved.template;
				} else {
					store.newSession.form = emptyForm();
					store.newSession.template = 'blank';
				}
				store.newSession.hasDraft = true;
			}
			if (machine && store.machines.includes(machine)) {
				store.newSession.form.machine = machine;
			} else if (
				!store.newSession.form.machine ||
				!store.machines.includes(store.newSession.form.machine)
			) {
				store.newSession.form.machine = store.machines[0] ?? '';
			}
			store.newSession.error = '';
			store.newSession.targets = null;
			store.newSession.pairError = '';
			store.newSession.paired = false;
			store.newSession.localLine = '';
			store.newSession.lineState = 'idle';
			store.newSession.open = true;
			void store.loadSpawnTargets();
			if (api.spawnProfiles) {
				api
					.spawnProfiles()
					.then((list) => {
						if (list && list.length > 0) store.newSession.profiles = list;
					})
					.catch(() => undefined);
			}
		},

		async loadSpawnTargets() {
			if (!api.spawnTargets) return;
			const seq = ++store.newSession.targetsSeq;
			let targets: SpawnTargets | null = null;
			try {
				targets = (await api.spawnTargets()) ?? null;
			} catch {
				targets = null;
			}
			if (seq === store.newSession.targetsSeq) {
				store.newSession.targets = targets;
			}
		},

		async recheckPairing() {
			const ns = store.newSession;
			const retryLine = ns.lineState === 'failed';
			if (retryLine) ns.lineState = 'idle';
			await store.loadSpawnTargets();
			if (retryLine) await store.loadLocalLine();
		},

		async loadLocalLine() {
			const ns = store.newSession;
			if (!api.machineShow || ns.lineState !== 'idle') return;
			ns.lineState = 'loading';
			try {
				const line = await api.machineShow();
				ns.localLine = JSON.stringify({
					id: line.id,
					device_id: line.device_id,
					fp: line.fp,
				});
				ns.lineState = 'ready';
			} catch {
				ns.lineState = 'failed';
			}
		},

		async pairMachine(line: string, label: string) {
			const ns = store.newSession;
			if (!api.machineAdd || ns.pairBusy) return;
			ns.pairBusy = true;
			ns.pairError = '';
			try {
				await api.machineAdd(line, label);
				ns.paired = true;
				await store.loadSpawnTargets();
			} catch (e) {
				ns.pairError = errorText(e);
			} finally {
				ns.pairBusy = false;
			}
		},

		closeNewSession() {
			if (store.newSession.hasDraft) {
				saveNewSessionDraft({
					form: { ...store.newSession.form },
					template: store.newSession.template,
				});
			}
			store.newSession.open = false;
			store.newSession.error = '';
		},

		async submitNewSession() {
			const form = store.newSession;
			if (form.busy || !form.form.machine || !form.form.folder.trim()) return;
			form.busy = true;
			form.error = '';
			try {
				const res = await api.spawn({
					...form.form,
					folder: form.form.folder.trim(),
				});
				const machine = form.form.machine;
				form.form = emptyForm();
				form.template = 'blank';
				form.hasDraft = false;
				clearNewSessionDraft();
				store.closeNewSession();
				if (res?.warning) {
					store.error = res.warning;
				}
				if (res?.state === 'proposed') {
					const mgrKey = roomKey({ kind: 'manager', machine });
					if (store.rooms.some((r) => roomKey(r.room) === mgrKey)) {
						await store.select(mgrKey);
					}
				}
			} catch (e) {
				form.error = spawnErrorText(e);
				if (form.form.permissionCards && CARDS_REFUSED.test(form.error)) {
					form.form.permissionCards = false;
					form.error +=
						' Approvals were switched off; start the session again to continue without them.';
				}
				saveNewSessionDraft({
					form: { ...form.form },
					template: form.template,
				});
			} finally {
				form.busy = false;
			}
		},

		openSwitch(targetKey?: string) {
			const key = targetKey ?? store.activeKey;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (!info || info.room.kind !== 'session') return;
			const normalized =
				info.agent === 'claude-code'
					? 'claude'
					: (info.agent as SpawnAgent | undefined);
			const agent =
				normalized && normalized in AGENT_MODELS ? normalized : 'claude';
			switchOriginActiveKey = store.activeKey;
			store.switcher.key = roomKey(info.room);
			store.switcher.agent = agent;
			store.switcher.model = store.switchModels[0];
			store.switcher.keepBypass = !!info.switch_bypass;
			store.switcher.error = '';
			store.switcher.open = true;
			modelTouched = false;
			void loadModels(agent, info);
		},

		pickSwitchAgent(agent: SpawnAgent) {
			store.switcher.agent = agent;
			store.switcher.model = store.switchModels[0];
			modelTouched = false;
			void loadModels(agent, switchRoom());
		},

		pickSwitchModel(model: string) {
			store.switcher.model = model;
			modelTouched = true;
		},

		setSwitchKeepBypass(keep: boolean) {
			store.switcher.keepBypass = keep;
		},

		closeSwitch() {
			switchOriginActiveKey = null;
			store.switcher.open = false;
			store.switcher.error = '';
			store.switcher.key = null;
			store.switcher.keepBypass = false;
		},

		async submitSwitch() {
			const sw = store.switcher;
			const key = sw.key;
			if (sw.busy || !sw.open || !key) return;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (
				store.activeKey !== switchOriginActiveKey ||
				!info ||
				info.room.kind !== 'session'
			) {
				sw.error =
					'The selected session changed. Reopen Switch agent for the session you want.';
				return;
			}
			if (info.local !== true && info.switch_available !== true) {
				sw.error =
					'Switch agent is available for local runner sessions or switch-capable remote sessions only.';
				return;
			}
			sw.busy = true;
			sw.error = '';
			try {
				const result = sw.keepBypass
					? await api.switchAgent(info.room, sw.agent, sw.model, true)
					: await api.switchAgent(info.room, sw.agent, sw.model);
				const nextId = result?.new_session?.id;
				if (
					typeof nextId !== 'string' ||
					nextId.trim().length === 0 ||
					/\s/.test(nextId) ||
					nextId === info.room.session
				) {
					sw.error =
						'The runner did not return a confirmed successor session id. Refresh rooms to check the session state.';
					return;
				}
				const nextKey = roomKey({
					kind: 'session',
					machine: info.room.machine,
					session: nextId,
				});
				if (info.room.session) {
					localHandoffFrom.set(nextKey, info.room.session);
				}
				let lastErr: unknown = null;
				for (let attempt = 0; attempt < 3; attempt++) {
					try {
						await store.loadRooms();
						lastErr = null;
						if (store.roomRef(nextKey)) break;
					} catch (e) {
						lastErr = e;
					}
				}
				if (store.roomRef(nextKey)) {
					store.closeSwitch();
					if (store.activeKey === key)
						await store.rebindActiveRoom(key, nextKey);
				} else {
					const detail = lastErr ? ` (${errorText(lastErr)})` : '';
					sw.error = `Switched to session ${nextId}, but it did not appear in the room list yet${detail}. Refresh rooms and open ${nextId}.`;
				}
			} catch (e) {
				sw.error = errorText(e);
			} finally {
				sw.busy = false;
			}
		},

		controllable(
			key: string | null,
			allowRemoteStop = false,
			allowRemoteRename = false,
			allowRemoteClose = false,
		): RoomInfo | null {
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (!info || info.room.kind !== 'session') return null;
			if (info.local !== false) return info;
			if (allowRemoteRename && info.can_rename === true) return info;
			if (allowRemoteClose && info.can_close === true) return info;
			return allowRemoteStop && info.can_stop === true ? info : null;
		},

		openControl(mode: ControlMode, targetKey?: string | null) {
			const key = targetKey ?? store.activeKey;
			const room = store.rooms.find((r) => roomKey(r.room) === key);
			let info: RoomInfo | null;
			if (mode === 'interrupt')
				info =
					room?.room.kind === 'session' &&
					room.can_interrupt === true &&
					room.state === 'working'
						? room
						: null;
			else if (mode === 'resume' || mode === 'restart' || mode === 'fork')
				info = store.lifecycleRoom(key, mode);
			else
				info = store.controllable(
					key,
					mode === 'force' || mode === 'stop',
					false,
					mode === 'delete',
				);
			if (!info || store.control.busy) return;
			if (
				(mode === 'force' || mode === 'stop' || mode === 'delete') &&
				(info.state === 'exited') !== (mode === 'delete')
			)
				return;
			if (mode === 'resume' && info.state !== 'exited') return;
			const inheritOpts = mode === 'resume' || mode === 'restart';
			store.control.key = roomKey(info.room);
			store.control.keys = [];
			store.control.error = '';
			store.control.stillRunning = false;
			store.control.showNoSandbox = inheritOpts && info.no_sandbox === true;
			store.control.showBypass = inheritOpts && info.bypass === true;
			store.control.noSandbox = inheritOpts && info.no_sandbox === true;
			store.control.bypass = inheritOpts && info.bypass === true;
			store.control.open = mode;
		},

		openClearClosed(keys: string[]) {
			if (store.control.busy) return;
			const valid: string[] = [];
			const seen = new Set<string>();
			for (const key of keys) {
				if (seen.has(key)) continue;
				seen.add(key);
				const info = store.controllable(key, false, false, true);
				if (info && info.state === 'exited') valid.push(key);
			}
			if (valid.length === 0) return;
			store.control.key = null;
			store.control.keys = valid;
			store.control.error = '';
			store.control.stillRunning = false;
			store.control.showNoSandbox = false;
			store.control.showBypass = false;
			store.control.noSandbox = false;
			store.control.bypass = false;
			store.control.open = 'clearClosed';
		},

		setControlNoSandbox(value: boolean) {
			store.control.noSandbox = value;
		},

		setControlBypass(value: boolean) {
			store.control.bypass = value;
		},

		async requestResume(targetKey?: string): Promise<boolean> {
			const key = targetKey ?? store.activeKey;
			const info = store.lifecycleRoom(key, 'resume');
			if (!info || store.control.busy) return false;
			if (info.no_sandbox === true || info.bypass === true) {
				store.openControl('resume', key);
				return true;
			}
			return store.lifecycleActive('resume', key);
		},

		async confirmControl() {
			const mode = store.control.open;
			if (mode === 'delete') await store.deleteActive();
			else if (mode === 'clearClosed') await store.clearClosedConfirmed();
			else if (mode === 'force') await store.forceStopActive();
			else if (mode === 'resume') await store.resumeConfirmed();
			else if (mode === 'restart') await store.restartActive();
			else if (mode === 'stop') await store.stopActive();
			else if (mode === 'interrupt' || mode === 'fork') {
				const ok =
					mode === 'interrupt'
						? await store.interruptActive()
						: await store.lifecycleActive('fork', store.control.key);
				if (!ok && !store.control.error && !store.control.busy)
					store.control.open = null;
			}
		},

		closeControl() {
			if (store.control.busy) return;
			store.control.open = null;
			store.control.keys = [];
			store.control.error = '';
			store.control.showNoSandbox = false;
			store.control.showBypass = false;
			store.control.noSandbox = false;
			store.control.bypass = false;
		},

		async runControl(
			key: string | null,
			wantExited: boolean,
			reportStill: boolean,
			act: (room: RoomRef) => Promise<boolean>,
		) {
			const info = store.controllable(key, !wantExited, false, wantExited);
			const ctl = store.control;
			if (!key || !info || ctl.busy) return;
			if ((info.state === 'exited') !== wantExited) return;
			ctl.key = key;
			ctl.busy = true;
			ctl.error = '';
			ctl.stillRunning = false;
			const gen = ++controlGen;
			const activeBound = key === store.activeKey;
			const current = () =>
				ctl.key === key &&
				gen === controlGen &&
				(!activeBound || store.activeKey === key);
			try {
				const done = await act(info.room);
				if (current()) {
					if (done) ctl.open = null;
					else if (reportStill) ctl.stillRunning = true;
				}
			} catch (e) {
				if (current()) ctl.error = errorText(e);
			} finally {
				ctl.busy = false;
			}
			await store.loadRooms().catch(() => undefined);
		},

		async stopActive() {
			const key =
				store.control.open === 'stop' ? store.control.key : store.activeKey;
			await store.runControl(key, false, true, async (room) => {
				return (await api.stop(room, false)).exited;
			});
			if (store.control.open === 'stop' && !store.control.error)
				store.control.open = null;
		},

		async forceStopActive() {
			if (store.control.open !== 'force') return;
			await store.runControl(store.control.key, false, true, async (room) => {
				return (await api.stop(room, true)).exited;
			});
		},

		async deleteActive() {
			if (store.control.open !== 'delete') return;
			await store.runControl(store.control.key, true, false, async (room) => {
				const key = roomKey(room);
				await api.remove(room);
				store.rooms = store.rooms.filter((r) => roomKey(r.room) !== key);
				delete store.messagesByRoom[key];
				delete store.draftsByRoom[key];
				savedDraftRevByRoom.delete(key);
				draftRevByRoom.delete(key);
				store.shownRooms.delete(key);
				if (store.activeKey === key) {
					const first = store.rooms[0];
					store.setReply(null);
					store.draftEpoch += 1;
					store.draft.text = '';
					trackedDraft = '';
					store.draft.attachments = [];
					store.activeKey = null;
					pruneUnusedHeldFiles();
					revokeUnusedPreviews();
					if (first && !lockedRoomKey) await store.select(roomKey(first.room));
				} else {
					pruneUnusedHeldFiles();
					revokeUnusedPreviews();
				}
				return true;
			});
		},

		async clearClosedConfirmed() {
			const ctl = store.control;
			if (ctl.open !== 'clearClosed' || ctl.busy) return;
			const targets = [...ctl.keys];
			ctl.busy = true;
			ctl.error = '';
			ctl.stillRunning = false;
			const failedKeys: string[] = [];
			let firstError = '';
			let activeDeleted = false;
			try {
				for (const key of targets) {
					const info = store.controllable(key, false, false, true);
					if (!info || info.state !== 'exited') continue;
					try {
						await api.remove(info.room);
						store.rooms = store.rooms.filter((r) => roomKey(r.room) !== key);
						delete store.messagesByRoom[key];
						delete store.draftsByRoom[key];
						savedDraftRevByRoom.delete(key);
						draftRevByRoom.delete(key);
						store.shownRooms.delete(key);
						if (store.activeKey === key) {
							activeDeleted = true;
							store.setReply(null);
							store.draftEpoch += 1;
							store.draft.text = '';
							trackedDraft = '';
							store.draft.attachments = [];
							store.activeKey = null;
						}
					} catch (e) {
						failedKeys.push(key);
						if (!firstError) firstError = errorText(e);
					}
				}
				pruneUnusedHeldFiles();
				revokeUnusedPreviews();
				if (activeDeleted && !lockedRoomKey && store.rooms[0]) {
					await store.select(roomKey(store.rooms[0].room));
				}
				if (failedKeys.length > 0) {
					ctl.keys = failedKeys;
					ctl.error = firstError;
				} else {
					ctl.open = null;
					ctl.keys = [];
				}
			} finally {
				ctl.busy = false;
			}
			await store.loadRooms().catch(() => undefined);
		},

		lifecycleRoom(key: string | null, op: LifecycleOp): RoomInfo | null {
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			if (!info || info.room.kind !== 'session') return null;
			return info[LIFECYCLE_FLAG[op]] === true ? info : null;
		},

		async lifecycleActive(
			op: LifecycleOp,
			target?: string | null,
			opts?: realApi.LifecycleOpts,
		): Promise<boolean> {
			const key = target === undefined ? store.activeKey : target;
			const info = store.lifecycleRoom(key, op);
			const ctl = store.control;
			if (!key || !info || ctl.busy || !api.lifecycle) return false;
			ctl.key = key;
			ctl.busy = true;
			ctl.error = '';
			ctl.stillRunning = false;
			let created: RoomRef | null = null;
			try {
				created =
					opts?.no_sandbox || opts?.bypass
						? await api.lifecycle(info.room, op, opts)
						: await api.lifecycle(info.room, op);
			} catch (e) {
				ctl.error = errorText(e);
			} finally {
				ctl.busy = false;
			}
			if (!created) return false;
			ctl.open = null;
			ctl.showNoSandbox = false;
			ctl.showBypass = false;
			ctl.noSandbox = false;
			ctl.bypass = false;
			await store.openCreated(created);
			return true;
		},

		async resumeConfirmed(): Promise<boolean> {
			if (store.control.open !== 'resume') return false;
			const opts: realApi.LifecycleOpts = {
				no_sandbox: store.control.noSandbox || undefined,
				bypass: store.control.bypass || undefined,
			};
			return store.lifecycleActive('resume', store.control.key, opts);
		},

		async restartActive(): Promise<boolean> {
			if (store.control.open !== 'restart') return false;
			const opts: realApi.LifecycleOpts = {
				no_sandbox: store.control.noSandbox || undefined,
				bypass: store.control.bypass || undefined,
			};
			return store.lifecycleActive('restart', store.control.key, opts);
		},

		async openCreated(room: RoomRef) {
			const key = roomKey(room);
			for (let i = 0; i < LIFECYCLE_SHOW_POLLS; i++) {
				await store.loadRooms().catch(() => undefined);
				if (store.rooms.some((r) => roomKey(r.room) === key)) {
					await store.select(key);
					return;
				}
				await new Promise((resolve) =>
					setTimeout(resolve, LIFECYCLE_SHOW_WAIT_MS),
				);
			}
		},

		async interruptActive(): Promise<boolean> {
			const key =
				store.control.open === 'interrupt'
					? store.control.key
					: store.activeKey;
			const info = store.rooms.find((r) => roomKey(r.room) === key);
			const ctl = store.control;
			if (
				!info ||
				info.room.kind !== 'session' ||
				info.can_interrupt !== true ||
				info.state !== 'working' ||
				ctl.busy ||
				!api.interrupt
			)
				return false;
			ctl.busy = true;
			ctl.error = '';
			let done = false;
			try {
				await api.interrupt(info.room);
				done = true;
			} catch (e) {
				ctl.error = errorText(e);
			} finally {
				ctl.busy = false;
			}
			if (done && ctl.open === 'interrupt') ctl.open = null;
			if (done) await store.loadRooms().catch(() => undefined);
			return done;
		},

		async renameActive(name: string, targetKey?: string): Promise<boolean> {
			const key = targetKey ?? store.activeKey;
			const info = store.controllable(key, false, true);
			const ctl = store.control;
			const next = name.trim();
			if (!info || ctl.busy || !next || !api.rename) return false;
			ctl.busy = true;
			ctl.error = '';
			let done = false;
			try {
				await api.rename(info.room, next);
				done = true;
			} catch (e) {
				ctl.error = errorText(e);
			} finally {
				ctl.busy = false;
			}
			if (done && ctl.open === 'interrupt') ctl.open = null;
			if (done) await store.loadRooms().catch(() => undefined);
			return done;
		},

		async jumpToHit(hit: ChatMessage): Promise<boolean> {
			const key = roomKey(hit.room);
			store.closeSearch();
			if (key !== store.activeKey) await store.select(key);
			for (let i = 0; i <= MAX_JUMP_PAGES; i++) {
				if (store.messagesByRoom[key]?.some((m) => m.id === hit.id)) {
					store.focusId = hit.id;
					return true;
				}
				if (!(await store.loadOlder())) break;
			}
			return false;
		},

		appendLocalMessage(room: RoomRef, id: string, bodyMd: string): ChatMessage {
			const key = roomKey(room);
			const dedupKey = id;
			let wireId = VALID_WIRE_MSG_ID.test(id) ? id : voiceWireIds.get(dedupKey);
			if (!wireId) {
				wireId = newMessageId();
				voiceWireIds.set(dedupKey, wireId);
			}
			const existing = (store.messagesByRoom[key] ?? []).find(
				(m) => m.id === wireId,
			);
			if (
				persistedVoiceSummaries.has(dedupKey) ||
				inFlightVoiceSummaries.has(dedupKey)
			) {
				return (
					existing ?? {
						v: 1,
						id: wireId,
						room,
						author: { kind: 'manager', id: 'voice-call' },
						ts_ms: Date.now(),
						kind: 'text',
						body_md: bodyMd,
					}
				);
			}
			const tsMs = existing?.ts_ms ?? Date.now();
			const msg: ChatMessage = existing ?? {
				v: 1,
				id: wireId,
				room,
				author: { kind: 'manager', id: 'voice-call' },
				ts_ms: tsMs,
				kind: 'text',
				body_md: bodyMd,
			};
			if (!existing) {
				store.messagesByRoom[key] = merge(store.messagesByRoom[key] ?? [], [
					msg,
				]);
			}
			const retryDelays = [1500, 4000, 10000];
			const persist = (attempt: number) => {
				inFlightVoiceSummaries.add(dedupKey);
				void api
					.send({ id: wireId, ts_ms: tsMs, room, body_md: bodyMd })
					.then((saved) => {
						persistedVoiceSummaries.add(dedupKey);
						inFlightVoiceSummaries.delete(dedupKey);
						replaceRow(key, wireId, saved);
					})
					.catch((e) => {
						if (attempt < retryDelays.length) {
							setTimeout(() => persist(attempt + 1), retryDelays[attempt]);
						} else {
							inFlightVoiceSummaries.delete(dedupKey);
							store.error = `Failed to save voice call note: ${
								e instanceof Error ? e.message : String(e)
							}`;
						}
					});
			};
			persist(0);
			return msg;
		},

		appendVoiceSummary(
			room: RoomRef,
			callId: string,
			bodyMd: string,
		): ChatMessage {
			return store.appendLocalMessage(room, `vc-summary-${callId}`, bodyMd);
		},
	});

	return store;
};

export type ManagerStore = ReturnType<typeof createManagerStore>;

let singleton: ManagerStore | null = null;

export const useManagerStore = (): ManagerStore => {
	singleton ??= createManagerStore({
		rooms: realApi.managerRooms,
		history: realApi.managerHistory,
		send: realApi.managerSend,
		putBlob: realApi.managerPutBlob,
		commands: realApi.managerCommands,
		search: realApi.managerSearch,
		queued: realApi.managerQueued,
		queuedWhy: realApi.managerQueuedWhy,
		cancel: realApi.managerCancel,
		submitDraft: realApi.managerSubmitDraft,
		clearDraft: realApi.managerClearDraft,
		dismissQuestion: realApi.managerDismissQuestion,
		dismissAllQuestions: realApi.managerDismissAllQuestions,
		resolveDialog: realApi.managerResolveDialog,
		agentModels: realApi.managerAgentModels,
		onMessage: realApi.onManagerMessage,
		onActivity: realApi.onManagerActivity,
		activitySnapshot: realApi.managerActivitySnapshot,
		onReceipt: realApi.onManagerReceipt,
		audit: realApi.managerAudit,
		spawn: realApi.managerSpawnSession,
		spawnProfiles: realApi.managerSpawnProfiles,
		spawnTargets: realApi.managerSpawnTargets,
		availableAgents: realApi.managerAvailableAgents,
		startManager: realApi.managerStart,
		machineShow: realApi.managerMachineShow,
		machineAdd: realApi.managerMachineAdd,
		switchAgent: realApi.managerSwitchAgent,
		stop: realApi.managerStop,
		remove: realApi.managerRemove,
		rename: realApi.managerRename,
		interrupt: realApi.managerInterrupt,
		lifecycle: realApi.managerLifecycle,
		caps: realApi.runnerCaps,
		status: realApi.runnerStatus,
		mentionInject: realApi.managerMentionInject,
	});
	return singleton;
};
