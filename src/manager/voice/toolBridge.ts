import {
	managerHistory,
	managerRooms,
	managerSend,
	managerSpawnSession,
} from '../api';
import type {
	ChatMessage,
	RoomInfo,
	SendParams,
	SpawnRequest,
	SpawnSessionResult,
} from '../types';
import type { SessionEventKind, VoiceCallSummary } from './types';

export interface VoiceToolBridgeDeps {
	listRooms: () => Promise<RoomInfo[]>;
	readHistory: (params: {
		room: RoomInfo['room'];
		limit?: number;
	}) => Promise<ChatMessage[]>;
	spawnSession: (req: SpawnRequest) => Promise<SpawnSessionResult>;
	sendMessage: (params: SendParams) => Promise<ChatMessage>;
	defaultMachine?: () => string;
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
	deps: VoiceToolBridgeDeps = defaultDeps(),
): Promise<ToolExecutionResult> {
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
				let machine = str(args.machine) || deps.defaultMachine?.() || '';
				if (!machine) {
					const rooms = await deps.listRooms();
					machine =
						rooms.find((r) => r.room.kind === 'manager' && r.local)?.room
							.machine ??
						rooms[0]?.room.machine ??
						'';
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
				return { ok: true, data: res };
			}

			case 'send_to_session': {
				const target = str(args.session_id) || str(args.name);
				const message = str(args.message) || str(args.text);
				if (!target) {
					return { ok: false, error: 'session_id is required' };
				}
				if (!message) {
					return { ok: false, error: 'message is required' };
				}
				const rooms = await deps.listRooms();
				const room = findSessionRoom(rooms, target);
				if (!room) {
					return { ok: false, error: `Session not found: ${target}` };
				}
				const sent = await deps.sendMessage({
					room: room.room,
					body_md: message,
				});
				return {
					ok: true,
					data: {
						sent: true,
						session_id: room.room.session ?? target,
						message_id: sent.id,
					},
				};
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
		});
	}
	return map;
}

export function detectSessionTransitions(
	prev: Map<string, SessionSnapshot>,
	next: Map<string, SessionSnapshot>,
	emittedKeys: Set<string>,
): DetectedSessionEvent[] {
	const events: DetectedSessionEvent[] = [];

	for (const [sessionId, cur] of next) {
		const before = prev.get(sessionId);
		if (!before) continue;

		if (
			(cur.state === 'exited' || cur.state === 'completed') &&
			before.state !== cur.state
		) {
			const key = `${sessionId}:completed`;
			if (!emittedKeys.has(key)) {
				emittedKeys.add(key);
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
					summary:
						cur.lastPreview ||
						`Session "${cur.name}" needs your input.`,
				});
			}
		}
	}

	return events;
}

export function formatCallSummaryMarkdown(summary: VoiceCallSummary): string {
	if (summary.summary_md?.trim()) {
		return summary.summary_md.trim();
	}
	const mins = Math.floor(summary.duration_sec / 60);
	const secs = Math.max(0, Math.round(summary.duration_sec % 60));
	const dur = mins > 0 ? `${mins}m ${secs}s` : `${secs}s`;
	const lines: string[] = [`**Voice Call Summary** (${dur})`];

	if (summary.actions.length > 0) {
		lines.push('', '**Actions**');
		for (const action of summary.actions) {
			const link = action.ref?.url
				? ` — [${action.ref.kind}:${action.ref.id}](${action.ref.url})`
				: action.ref
					? ` — \`${action.ref.kind}:${action.ref.id}\``
					: '';
			lines.push(`- **${action.title}** (${action.status})${link}`);
		}
	}

	if (summary.transcript.length > 0) {
		lines.push('', '**Transcript**');
		for (const entry of summary.transcript) {
			const who = entry.role === 'user' ? 'You' : 'Assistant';
			lines.push(`- **${who}:** ${entry.text}`);
		}
	}

	return lines.join('\n');
}
