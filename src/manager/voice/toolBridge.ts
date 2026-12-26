import {
	managerHistory,
	managerRooms,
	managerSend,
	managerSpawnSession,
} from '../api';
import { isOwnerMessage } from '../components/viewHelpers';
import type {
	ChatMessage,
	RoomInfo,
	RoomRef,
	SendParams,
	SpawnRequest,
	SpawnSessionResult,
} from '../types';
import type {
	SessionEventKind,
	VoiceActionCard,
	VoiceActionRef,
	VoiceCallContext,
	VoiceCallContextMessage,
	VoiceCallContextSession,
	VoiceCallSummary,
	VoiceContextUpdateMessage,
	VoiceTranscriptItem,
} from './types';

export interface VoiceToolBridgeDeps {
	listRooms: () => Promise<RoomInfo[]>;
	readHistory: (params: {
		room: RoomInfo['room'];
		limit?: number;
	}) => Promise<ChatMessage[]>;
	spawnSession: (req: SpawnRequest) => Promise<SpawnSessionResult>;
	sendMessage: (params: SendParams) => Promise<ChatMessage>;
	postToChat?: (note: {
		markdown: string;
		title?: string;
	}) => Promise<void> | void;
	defaultMachine?: () => string;
	activeRoom?: () => RoomRef | null | undefined;
}

export interface ToolExecutionResult {
	ok: boolean;
	data?: unknown;
	error?: string;
}

const defaultDeps = (): VoiceToolBridgeDeps => ({
	listRooms: managerRooms,
	readHistory: ({ room, limit }) => managerHistory({ room, limit }),
	spawnSession: managerSpawnSession,
	sendMessage: managerSend,
});

const str = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');
const bool = (v: unknown): boolean => v === true;

const isFilesystemPath = (value: string): boolean =>
	/^(?:\/|~[\\/]|[A-Za-z]:[\\/])/.test(value);

const DEAD_MANAGER_STATES = new Set([
	'stopped',
	'dead',
	'expired',
	'exited',
	'offline',
]);

const isManagerStopped = (room: RoomInfo): boolean => {
	if (room.manager_running === false) return true;
	const state = (room.state ?? '').trim().toLowerCase();
	return DEAD_MANAGER_STATES.has(state);
};

const CURRENT_SESSION_ALIASES = new Set(['', 'current', 'this', 'here']);

const findSessionRoom = (
	rooms: RoomInfo[],
	sessionIdOrName: string,
): RoomInfo | undefined => {
	const needle = sessionIdOrName.trim();
	if (!needle) return undefined;
	const sessions = rooms.filter((r) => r.room.kind === 'session');
	const exact = sessions.find((r) => r.room.session === needle);
	if (exact) return exact;
	const lower = needle.toLowerCase();
	return sessions.find(
		(r) =>
			r.title.toLowerCase() === lower ||
			r.title.toLowerCase().includes(lower) ||
			(r.room.session?.toLowerCase().startsWith(lower) ?? false),
	);
};

export async function executeVoiceTool(
	name: string,
	args: Record<string, unknown>,
	depsOverride?: Partial<VoiceToolBridgeDeps>,
): Promise<ToolExecutionResult> {
	const deps: VoiceToolBridgeDeps = { ...defaultDeps(), ...depsOverride };
	try {
		switch (name) {
			case 'list_sessions': {
				const rooms = await deps.listRooms();
				const sessions = rooms
					.filter((r) => r.room.kind === 'session')
					.map((r) => ({
						session_id: r.room.session ?? '',
						name: r.title,
						machine: r.room.machine,
						agent: r.agent ?? '',
						state: r.state ?? 'unknown',
						project: r.project ?? '',
						branch: r.branch ?? '',
						task: r.task ?? '',
						open_questions: r.questions?.length ?? 0,
						last_preview: r.last?.body_md?.slice(0, 160) ?? '',
					}));
				return { ok: true, data: { sessions, count: sessions.length } };
			}

			case 'read_session_status': {
				const target = str(args.session_id) || str(args.name);
				if (!target) {
					return { ok: false, error: 'session_id is required' };
				}
				const rooms = await deps.listRooms();
				const room = findSessionRoom(rooms, target);
				if (!room) {
					return { ok: false, error: `Session not found: ${target}` };
				}
				let recent: Array<{ author: string; text: string; ts_ms: number }> = [];
				try {
					const history = await deps.readHistory({
						room: room.room,
						limit: 6,
					});
					recent = history.slice(-6).map((m) => ({
						author: m.author.kind,
						text: m.body_md.slice(0, 300),
						ts_ms: m.ts_ms,
					}));
				} catch {
					// Return room metadata even if history fetch fails.
				}
				return {
					ok: true,
					data: {
						session_id: room.room.session ?? '',
						name: room.title,
						machine: room.room.machine,
						agent: room.agent ?? '',
						state: room.state ?? 'unknown',
						project: room.project ?? '',
						branch: room.branch ?? '',
						task: room.task ?? '',
						stuck: room.stuck ?? null,
						open_questions: (room.questions ?? []).map((q) => q.text),
						recent_messages: recent,
					},
				};
			}

			case 'spawn_session': {
				const folder = str(args.workspace) || str(args.folder);
				const harness = str(args.harness) || str(args.agent) || 'claude-code';
				const prompt = str(args.prompt);
				if (!folder) {
					return { ok: false, error: 'workspace folder is required' };
				}
				const rooms = await deps.listRooms();
				const folderLower = folder.toLowerCase();
				const matchedSession = rooms.find(
					(r) =>
						r.room.kind === 'session' &&
						(r.room.session?.trim().toLowerCase() === folderLower ||
							r.title.trim().toLowerCase() === folderLower),
				);
				if (matchedSession) {
					const sid = matchedSession.room.session ?? matchedSession.title;
					return {
						ok: false,
						error: `"${folder}" matches existing session "${matchedSession.title}" (${sid}), not a filesystem path. Use send_to_session(session_id="${sid}", message="/tm ...") instead.`,
					};
				}
				if (!isFilesystemPath(folder)) {
					return {
						ok: false,
						error: `workspace must be an absolute filesystem path starting with "/", "~/", "~\\", or a drive letter (e.g. "C:\\"), got "${folder}".`,
					};
				}
				const managerRooms = rooms.filter((r) => r.room.kind === 'manager');
				let machine = str(args.machine) || deps.defaultMachine?.() || '';
				if (!machine) {
					machine =
						managerRooms.find((r) => r.local && !isManagerStopped(r))?.room
							.machine ??
						managerRooms.find((r) => !isManagerStopped(r))?.room.machine ??
						managerRooms.find((r) => r.local)?.room.machine ??
						rooms[0]?.room.machine ??
						'';
				}
				const targetManager = managerRooms.find(
					(r) => r.room.machine === machine,
				);
				if (targetManager && isManagerStopped(targetManager)) {
					const reason = (targetManager.state ?? '').trim() || 'stopped';
					return {
						ok: false,
						error: `Manager on "${machine}" is ${reason} and cannot spawn sessions. Start the Manager first.`,
					};
				}
				const req: SpawnRequest = {
					agent: harness,
					machine,
					folder,
					name: str(args.name),
					task: str(args.task),
					prompt,
					model: str(args.model) || undefined,
					noSandbox: bool(args.no_sandbox) || bool(args.noSandbox),
					bypass: bool(args.bypass),
					permissionCards: bool(args.permission_cards),
					checkpoints: bool(args.checkpoints),
				};
				const res = await deps.spawnSession(req);
				const note =
					res.state === 'started' && res.session_id
						? `Spawn request sent and session ${res.session_id} started on ${machine || 'local machine'}.`
						: `Spawn proposal sent to Manager on ${machine || 'local machine'}; the session is not running yet until approved and started.`;
				return {
					ok: true,
					data: {
						...res,
						proposal_sent: true,
						note,
					},
				};
			}

			case 'send_to_session': {
				const rawTarget = str(args.session_id) || str(args.name);
				const message = str(args.message) || str(args.text);
				if (!message) {
					return { ok: false, error: 'message is required' };
				}
				const wantsCurrent = CURRENT_SESSION_ALIASES.has(
					rawTarget.toLowerCase(),
				);
				let targetRoom: RoomRef | undefined;
				if (wantsCurrent) {
					const current = deps.activeRoom?.();
					if (
						!current ||
						current.kind !== 'session' ||
						!current.session?.trim()
					) {
						return {
							ok: false,
							error:
								'session_id is required when the current call room is not a session',
						};
					}
					const rooms = await deps.listRooms();
					const matched = rooms.find(
						(r) =>
							r.room.kind === 'session' &&
							r.room.session === current.session &&
							r.room.machine === current.machine,
					);
					targetRoom = matched?.room ?? current;
				} else {
					const rooms = await deps.listRooms();
					const room = findSessionRoom(rooms, rawTarget);
					if (!room) {
						return { ok: false, error: `Session not found: ${rawTarget}` };
					}
					targetRoom = room.room;
				}
				const sent = await deps.sendMessage({
					room: targetRoom,
					body_md: message,
				});
				return {
					ok: true,
					data: {
						sent: true,
						session_id: targetRoom.session ?? rawTarget,
						message_id: sent.id,
					},
				};
			}

			case 'post_to_chat': {
				const markdown = str(args.markdown) || str(args.text) || str(args.body);
				const title = str(args.title);
				if (!markdown) {
					return { ok: false, error: 'markdown is required' };
				}
				if (!deps.postToChat) {
					return {
						ok: false,
						error: 'post_to_chat is not available in this session',
					};
				}
				const formatted = title ? `**${title}**\n\n${markdown}` : markdown;
				await deps.postToChat({
					markdown: formatted,
					...(title ? { title } : {}),
				});
				return { ok: true, data: { posted: true } };
			}

			default:
				return { ok: false, error: `Unsupported client tool: ${name}` };
		}
	} catch (err) {
		return {
			ok: false,
			error: err instanceof Error ? err.message : String(err),
		};
	}
}

export interface SessionSnapshot {
	sessionId: string;
	name: string;
	state: string;
	questionIds: string;
	dialogId: string;
	stuck: string;
	lastPreview: string;
	lastMessageId: string;
	lastFromOwner: boolean;
}

export interface DetectedSessionEvent {
	key: string;
	session_id: string;
	name: string;
	event: SessionEventKind;
	summary: string;
}

export function snapshotSessions(
	rooms: RoomInfo[],
): Map<string, SessionSnapshot> {
	const map = new Map<string, SessionSnapshot>();
	for (const r of rooms) {
		if (r.room.kind !== 'session' || !r.room.session) continue;
		map.set(r.room.session, {
			sessionId: r.room.session,
			name: r.title || r.room.session,
			state: (r.state ?? '').toLowerCase(),
			questionIds: (r.questions ?? []).map((q) => q.id).join(','),
			dialogId: r.active_dialog?.dialog_id ?? '',
			stuck: r.stuck ?? '',
			lastPreview: r.last?.body_md?.slice(0, 140) ?? '',
			lastMessageId: r.last?.id ?? '',
			lastFromOwner: r.last ? isOwnerMessage(r.last) : false,
		});
	}
	return map;
}

export function detectSessionTransitions(
	prev: Map<string, SessionSnapshot>,
	next: Map<string, SessionSnapshot>,
	emittedKeys: Set<string>,
	delegatedSessionIds?: Set<string>,
): DetectedSessionEvent[] {
	const events: DetectedSessionEvent[] = [];

	for (const [sessionId, cur] of next) {
		const before = prev.get(sessionId);
		if (!before) continue;

		if (
			(cur.state === 'working' || cur.state === 'running') &&
			before.state !== cur.state
		) {
			emittedKeys.delete(`${sessionId}:completed`);
		}

		let emittedCompletedForSession = false;
		if (
			(cur.state === 'exited' || cur.state === 'completed') &&
			before.state !== cur.state
		) {
			const key = `${sessionId}:completed`;
			if (!emittedKeys.has(key)) {
				emittedKeys.add(key);
				emittedCompletedForSession = true;
				events.push({
					key,
					session_id: sessionId,
					name: cur.name,
					event: 'completed',
					summary:
						cur.lastPreview || `Session "${cur.name}" finished (${cur.state}).`,
				});
			}
		}

		if (
			!emittedCompletedForSession &&
			delegatedSessionIds?.has(sessionId) &&
			cur.lastPreview &&
			!cur.lastFromOwner &&
			(cur.lastMessageId !== before.lastMessageId ||
				cur.lastPreview !== before.lastPreview)
		) {
			const sig = cur.lastMessageId || cur.lastPreview;
			const key = `${sessionId}:reply:${sig}`;
			if (!emittedKeys.has(key)) {
				emittedKeys.add(key);
				events.push({
					key,
					session_id: sessionId,
					name: cur.name,
					event: 'completed',
					summary: cur.lastPreview,
				});
			}
		}

		const isErrorState =
			(cur.state === 'error' || cur.state === 'failed') &&
			before.state !== cur.state;
		const newlyStuck = !!cur.stuck && cur.stuck !== before.stuck;
		if (isErrorState || newlyStuck) {
			const sig = cur.stuck || cur.state;
			const key = `${sessionId}:error:${sig}`;
			if (!emittedKeys.has(key)) {
				emittedKeys.add(key);
				events.push({
					key,
					session_id: sessionId,
					name: cur.name,
					event: 'error',
					summary: cur.stuck || `Session "${cur.name}" hit an error.`,
				});
			}
		}

		const newQuestion =
			!!cur.questionIds && cur.questionIds !== before.questionIds;
		const newDialog = !!cur.dialogId && cur.dialogId !== before.dialogId;
		const enteredWaiting =
			(cur.state === 'needs_answer' || cur.state === 'blocked') &&
			before.state !== cur.state;
		if (newQuestion || newDialog || enteredWaiting) {
			const sig = `${cur.questionIds}|${cur.dialogId}|${cur.state}`;
			const key = `${sessionId}:needs_answer:${sig}`;
			if (!emittedKeys.has(key)) {
				emittedKeys.add(key);
				events.push({
					key,
					session_id: sessionId,
					name: cur.name,
					event: 'needs_answer',
					summary: cur.lastPreview || `Session "${cur.name}" needs your input.`,
				});
			}
		}
	}

	return events;
}

const MAX_CONTEXT_MESSAGES = 20;
export const VOICE_CONTEXT_MESSAGE_MAX_CHARS = 600;
const MAX_CONTEXT_MESSAGE_CHARS = VOICE_CONTEXT_MESSAGE_MAX_CHARS;
const MAX_CONTEXT_SESSIONS = 25;

const VOICE_CALL_SELF_ID_PREFIXES = [
	'vc-summary-',
	'vc-note-',
	'vc-tool-',
	'vc-act-',
];

const collapseContextText = (raw: string, maxChars: number): string => {
	const cleaned = raw.replace(/\s+/g, ' ').trim();
	if (!cleaned) return '';
	if (cleaned.length <= maxChars) return cleaned;
	return `${cleaned.slice(0, Math.max(1, maxChars - 1)).trimEnd()}…`;
};

export function formatChatMessageForVoiceContext(
	msg: ChatMessage,
	maxChars = VOICE_CONTEXT_MESSAGE_MAX_CHARS,
): VoiceContextUpdateMessage | null {
	if (msg.author.kind === 'system' || msg.author.id === 'voice-call') {
		return null;
	}
	if (
		msg.id &&
		VOICE_CALL_SELF_ID_PREFIXES.some((prefix) => msg.id.startsWith(prefix))
	) {
		return null;
	}

	let role: VoiceContextUpdateMessage['role'] = isOwnerMessage(msg)
		? 'user'
		: 'assistant';
	let rawText = msg.body_md?.trim() ?? '';

	if (msg.kind === 'decision' || msg.decision) {
		role = 'decision';
		const parts: string[] = [];
		if (msg.decision?.permit) {
			const p = msg.decision.permit;
			parts.push(
				`Permission (${p.tool}): ${p.text}${p.path ? ` [${p.path}]` : ''}`,
			);
		} else if (msg.decision?.spawn) {
			parts.push(`Spawn request: ${msg.decision.spawn.summary}`);
		} else if (rawText) {
			parts.push(rawText);
		}
		if (msg.decision?.closed) {
			parts.push(`status: ${msg.decision.closed}`);
		}
		rawText = parts.join(' — ');
	} else if (msg.poll) {
		role = 'decision';
		const qText =
			msg.poll.questions
				?.map((q) => q.question || q.header)
				.filter(Boolean)
				.join('; ') || rawText;
		const statusParts: string[] = [];
		if (msg.poll.picked) statusParts.push(`picked: ${msg.poll.picked}`);
		if (msg.poll.closed) statusParts.push(`closed: ${msg.poll.closed}`);
		rawText = [
			qText ? `Poll: ${qText}` : 'Poll',
			statusParts.length > 0 ? `(${statusParts.join(', ')})` : '',
		]
			.filter(Boolean)
			.join(' ');
	} else if (msg.artifact) {
		role = 'tool';
		const detail = msg.artifact.summary || rawText;
		rawText = `Artifact ${msg.artifact.action} ${msg.artifact.name}${detail ? `: ${detail}` : ''}`;
	}

	const text = collapseContextText(rawText, maxChars);
	if (!text) return null;

	return {
		...(msg.id ? { id: msg.id } : {}),
		role,
		text,
		...(typeof msg.ts_ms === 'number' && Number.isFinite(msg.ts_ms)
			? { ts_ms: msg.ts_ms }
			: {}),
	};
}

export function buildFallbackCallSummary(params: {
	callId: string;
	durationSec: number;
	transcript: VoiceTranscriptItem[];
	actions: VoiceActionCard[];
}): VoiceCallSummary | null {
	const turns = params.transcript
		.map((t) => ({ role: t.role, text: t.text.trim() }))
		.filter((t) => t.text.length > 0);
	if (turns.length === 0) {
		return null;
	}
	return {
		call_id: params.callId || 'call',
		duration_sec: Math.max(0, Math.round(params.durationSec)),
		transcript: turns,
		actions: [...(params.actions ?? [])],
		summary_md: '',
	};
}

export function buildVoiceCallContext(params: {
	activeRoom?: RoomInfo | null;
	messages?: ChatMessage[];
	rooms?: RoomInfo[];
}): VoiceCallContext | undefined {
	const { activeRoom, messages = [], rooms = [] } = params;
	const ctx: VoiceCallContext = {};

	if (activeRoom) {
		const roomName = activeRoom.title?.trim();
		if (roomName) ctx.room_name = roomName;
		if (activeRoom.room?.kind) ctx.room_kind = activeRoom.room.kind;
		if (activeRoom.agent) ctx.agent = activeRoom.agent;
		if (activeRoom.state) ctx.status = activeRoom.state;
	}

	const recentMessages: VoiceCallContextMessage[] = [];
	for (const m of messages) {
		if (m.author.kind === 'system') continue;
		const text = m.body_md?.trim();
		if (!text) continue;
		recentMessages.push({
			role: isOwnerMessage(m) ? 'user' : 'assistant',
			text: text.slice(0, MAX_CONTEXT_MESSAGE_CHARS),
		});
	}
	if (recentMessages.length > 0) {
		ctx.recent_messages = recentMessages.slice(-MAX_CONTEXT_MESSAGES);
	}

	const sessionRooms = rooms.filter(
		(r) => r.room.kind === 'session' && !!r.room.session?.trim(),
	);
	const activeFirst = [
		...sessionRooms.filter((r) => r.state !== 'exited'),
		...sessionRooms.filter((r) => r.state === 'exited'),
	];
	const sessions: VoiceCallContextSession[] = activeFirst
		.slice(0, MAX_CONTEXT_SESSIONS)
		.map((r) => ({
			id: r.room.session!.trim(),
			name: r.title?.trim() || r.room.session!.trim(),
			machine: r.room.machine,
			agent: r.agent ?? '',
			status: r.state ?? 'unknown',
		}));
	if (sessions.length > 0) {
		ctx.sessions = sessions;
	}

	return Object.keys(ctx).length > 0 ? ctx : undefined;
}

const formatActionRefSuffix = (ref?: VoiceActionRef): string => {
	if (!ref) return '';
	return ref.url
		? ` — [${ref.kind}:${ref.id}](${ref.url})`
		: ` — \`${ref.kind}:${ref.id}\``;
};

export const LIVE_ACTION_TOOLS = new Set([
	'spawn_session',
	'send_to_session',
	'create_task',
	'create_promise',
]);

export function formatLiveActionNote(params: {
	tool: string;
	title: string;
	detail?: string;
	ref?: VoiceActionRef;
}): string {
	const detail = params.detail?.trim();
	const suffix = formatActionRefSuffix(params.ref);
	const detailPart = detail ? ` · ${detail.slice(0, 140)}` : '';
	return `• **${params.title.trim()}**${detailPart}${suffix}`;
}

export function formatCallSummaryMarkdown(summary: VoiceCallSummary): string {
	if (summary.summary_md?.trim()) {
		return summary.summary_md.trim();
	}
	const mins = Math.floor(summary.duration_sec / 60);
	const secs = Math.max(0, Math.round(summary.duration_sec % 60));
	const dur = mins > 0 ? `${mins}m ${secs}s` : `${secs}s`;
	const lines: string[] = [`**Voice Call Summary** · ${dur}`];

	if (summary.headline?.trim()) {
		lines.push('', summary.headline.trim());
	}

	if (summary.bullets && summary.bullets.length > 0) {
		lines.push('');
		for (const bullet of summary.bullets) {
			const clean = bullet.trim();
			if (clean) lines.push(`• ${clean}`);
		}
	}

	if (summary.actions.length > 0) {
		lines.push('', '**Actions**');
		for (const action of summary.actions) {
			const glyph =
				action.status === 'done'
					? '✓'
					: action.status === 'error' || action.status === 'denied'
						? '✕'
						: '•';
			const link = formatActionRefSuffix(action.ref);
			lines.push(`${glyph} **${action.title}** (${action.status})${link}`);
		}
	}

	if (summary.next_steps && summary.next_steps.length > 0) {
		lines.push('', '**Next steps**');
		for (const step of summary.next_steps) {
			const clean = step.trim();
			if (clean) lines.push(`• ${clean}`);
		}
	}

	if (summary.transcript.length > 0) {
		lines.push('', '**Highlights**');
		for (const entry of summary.transcript) {
			const who = entry.role === 'user' ? 'You' : 'Assistant';
			lines.push(`• **${who}:** ${entry.text}`);
		}
	}

	return lines.join('\n');
}
