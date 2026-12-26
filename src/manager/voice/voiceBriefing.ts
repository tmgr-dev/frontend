import { parseStoredToken, TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import { decisionsList } from '../../decisions/api';
import type { CardPriority, CardView } from '../../decisions/types';
import type { RoutineEntry } from '../../types/dailyRoutine';
import { managerRooms } from '../api';
import { isOwnerMessage } from '../components/viewHelpers';
import { readStoredToken, type RoutinesAuth } from '../routinesClient';
import { roomKey, type ChatMessage, type RoomInfo } from '../types';
import { VOICE_CONTEXT_MESSAGE_MAX_CHARS } from './toolBridge';
import type {
	VoiceCallContext,
	VoiceCallContextMessage,
	VoiceCallContextSession,
} from './types';
import { isTokenNearExpiry, refreshStoredVoiceToken } from './voiceCallClient';

export const VOICE_BRIEFING_SPEAKER_ID = 'voice-briefing';
export const VOICE_BRIEFING_MAX_ITEMS = 5;

const MAX_CALL_CONTEXT_SESSIONS = 12;
const MAX_SPOKEN_TITLE_CHARS = 90;
const MAX_SPOKEN_PREVIEW_CHARS = 95;
const MAX_CALL_CONTEXT_CHARS = 3600;
const DEFAULT_SOURCE_TIMEOUT_MS = 8000;

export type VoiceBriefingLocale = 'en' | 'ru';
export type VoiceBriefingTimeOfDay = 'morning' | 'afternoon' | 'evening';
export type VoiceBriefingSource = 'decisions' | 'routines' | 'agentReplies';

export interface BriefingDecisionItem {
	id: string;
	title: string;
	priority: CardPriority;
	blocking: boolean;
	recommendedOption?: string;
	sourceAgent?: string;
}

export interface BriefingRoutineItem {
	id: string;
	title: string;
	time?: string;
	overdue: boolean;
}

export interface BriefingAgentReplyItem {
	roomKey: string;
	sessionId?: string;
	title: string;
	agent?: string;
	waiting: boolean;
	unreadCount: number;
	preview: string;
}

export interface VoiceBriefingResult {
	generatedAtMs: number;
	locale: VoiceBriefingLocale;
	timeOfDay: VoiceBriefingTimeOfDay;
	decisions: BriefingDecisionItem[];
	routines: BriefingRoutineItem[];
	agentReplies: BriefingAgentReplyItem[];
	totalDecisions: number;
	totalRoutines: number;
	totalAgentReplies: number;
	isEmpty: boolean;
	spokenScript: string;
	callContext: VoiceCallContext;
	partialFailures: VoiceBriefingSource[];
}

export interface BuildVoiceBriefingOptions {
	locale?: string;
	now?: Date;
	maxItems?: number;
	rooms?: RoomInfo[];
	unreadByRoom?: Record<string, number>;
	messagesByRoom?: Record<string, ChatMessage[]>;
	listDecisions?: () => Promise<CardView[]>;
	listTodayRoutines?: (dateStr: string) => Promise<RoutineEntry[]>;
	listRooms?: () => Promise<RoomInfo[]>;
	routinesAuth?: RoutinesAuth;
	fetchImpl?: typeof fetch;
	sourceTimeoutMs?: number;
}

const PRIORITY_RANK: Record<CardPriority, number> = {
	urgent: 0,
	high: 1,
	medium: 2,
	low: 3,
};

export const normalizeBriefingLocale = (
	locale?: string,
): VoiceBriefingLocale => {
	const raw = (locale ?? '').trim().toLowerCase();
	return raw.startsWith('ru') ? 'ru' : 'en';
};

export const getTimeOfDay = (date: Date): VoiceBriefingTimeOfDay => {
	const hour = date.getHours();
	if (hour < 12) return 'morning';
	if (hour < 18) return 'afternoon';
	return 'evening';
};

export const formatLocalDate = (date: Date): string => {
	const y = date.getFullYear();
	const m = String(date.getMonth() + 1).padStart(2, '0');
	const d = String(date.getDate()).padStart(2, '0');
	return `${y}-${m}-${d}`;
};

const formatLocalTimeHHMM = (date: Date): string =>
	`${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;

const truncateClean = (text: string, maxChars: number): string => {
	if (text.length <= maxChars) return text;
	const slice = text.slice(0, maxChars).trimEnd();
	const lastSpace = slice.lastIndexOf(' ');
	const cut =
		lastSpace >= Math.floor(maxChars * 0.6) ? slice.slice(0, lastSpace) : slice;
	return `${cut.replace(/[,:;.\-\s]+$/, '')}.`;
};

export const sanitizeForSpeech = (
	raw: string | undefined | null,
	maxChars = MAX_SPOKEN_TITLE_CHARS,
): string => {
	if (!raw) return '';
	let text = raw
		.replace(/```[\s\S]*?```/g, ' ')
		.replace(/!\[([^\]]*)\]\([^)]+\)/g, '$1')
		.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
		.replace(/https?:\/\/\S+/gi, ' ')
		.replace(/`([^`]*)`/g, '$1')
		.replace(/\[(?:id|card|session|ref|task)\s*:\s*[^\]]+\]/gi, ' ')
		.replace(
			/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi,
			' ',
		)
		.replace(
			/\b(?:card|sess|session|task|room|msg|call|tmgr|req|dec)[_-][a-z0-9_-]{4,}\b/gi,
			' ',
		)
		.replace(/\b[0-9a-f]{12,}\b/gi, ' ')
		.replace(/^#{1,6}\s+/gm, '')
		.replace(/^>\s?/gm, '')
		.replace(/^\s*[-*•+]\s+/gm, '')
		.replace(/(\*\*|__|~~|\*|_)/g, '')
		.replace(/[|~^<>]/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();

	text = text.replace(/^[,:;\-–—\s]+|[,:;\-–—\s]+$/g, '').trim();
	if (!text) return '';
	return truncateClean(text, maxChars);
};

const DEFAULT_ROUTINES_API_BASE = 'https://api.tmgr.dev/api/';

const readEnvApiBaseUrl = (): string => {
	if (typeof process !== 'undefined' && process.env?.VITE_API_BASE_URL) {
		return process.env.VITE_API_BASE_URL;
	}
	return DEFAULT_ROUTINES_API_BASE;
};

const readBriefingStoredToken = (): string => {
	if (typeof window === 'undefined') return '';
	try {
		const parsed = parseStoredToken(
			window.localStorage.getItem(TOKEN_STORAGE_KEY),
		);
		if (parsed?.token) return parsed.token;
	} catch {
		// Fall through to legacy plain-string token reader.
	}
	return readStoredToken(window.localStorage);
};

const defaultRoutinesAuth = (): RoutinesAuth => ({
	baseUrl: readEnvApiBaseUrl(),
	token: readBriefingStoredToken(),
});

export const fetchTodayRoutines = async (
	dateStr: string,
	auth: RoutinesAuth = defaultRoutinesAuth(),
	fetchImpl: typeof fetch = fetch,
	signal?: AbortSignal,
	refreshTokenFn?: (
		apiBase: string,
		staleToken: string | null,
		opts?: { forceRefresh?: boolean },
	) => Promise<string | null>,
): Promise<RoutineEntry[]> => {
	const baseUrl = auth.baseUrl?.trim() || readEnvApiBaseUrl();
	let token = auth.token?.trim() || readBriefingStoredToken();
	const doRefresh = refreshTokenFn ?? refreshStoredVoiceToken;
	let didRefresh = false;

	if (!token || isTokenNearExpiry(token)) {
		const fresh = await doRefresh(baseUrl, token || null, {
			forceRefresh: false,
		});
		if (fresh) {
			token = fresh;
			didRefresh = true;
		}
	}
	if (!baseUrl || !token) return [];

	const base = baseUrl.endsWith('/') ? baseUrl : `${baseUrl}/`;
	const params = new URLSearchParams({ from: dateStr, to: dateStr });
	const url = `${base}daily-routines/expand?${params.toString()}`;
	const request = (bearer: string) =>
		fetchImpl(url, {
			method: 'GET',
			headers: {
				Accept: 'application/json',
				Authorization: `Bearer ${bearer}`,
			},
			...(signal ? { signal } : {}),
		});

	let response = await request(token);
	if (response.status === 401 && !didRefresh && !signal?.aborted) {
		const fresh = await doRefresh(baseUrl, token, { forceRefresh: true });
		if (fresh && fresh !== token) {
			response = await request(fresh);
		}
	}
	if (!response.ok) {
		throw new Error(`Routines request failed (${response.status})`);
	}
	const payload = (await response.json()) as
		RoutineEntry[] | { data?: RoutineEntry[] };
	if (Array.isArray(payload)) return payload;
	if (payload && Array.isArray(payload.data)) return payload.data;
	return [];
};

const sortOpenDecisions = (cards: CardView[]): CardView[] =>
	cards
		.filter((c) => c.state === 'open' && !c.withdrawn)
		.sort((a, b) => {
			if (a.blocking !== b.blocking) return a.blocking ? -1 : 1;
			const pa = PRIORITY_RANK[a.priority] ?? 2;
			const pb = PRIORITY_RANK[b.priority] ?? 2;
			if (pa !== pb) return pa - pb;
			const ra =
				typeof a.manual_rank === 'number'
					? a.manual_rank
					: Number.MAX_SAFE_INTEGER;
			const rb =
				typeof b.manual_rank === 'number'
					? b.manual_rank
					: Number.MAX_SAFE_INTEGER;
			if (ra !== rb) return ra - rb;
			return (b.updated_ms ?? b.created_ms) - (a.updated_ms ?? a.created_ms);
		});

const extractBriefingDecisions = (
	cards: CardView[],
	maxItems: number,
): { items: BriefingDecisionItem[]; total: number } => {
	const open = sortOpenDecisions(cards);
	const items: BriefingDecisionItem[] = open.slice(0, maxItems).map((card) => {
		const rec = card.options?.find((o) => o.recommended)?.label?.trim();
		return {
			id: card.id,
			title: card.title?.trim() || card.question?.trim() || 'Decision',
			priority: card.priority,
			blocking: Boolean(card.blocking),
			...(rec ? { recommendedOption: rec } : {}),
			...(card.source?.agent ? { sourceAgent: card.source.agent } : {}),
		};
	});
	return { items, total: open.length };
};

const extractBriefingRoutines = (
	entries: RoutineEntry[],
	now: Date,
	maxItems: number,
): { items: BriefingRoutineItem[]; total: number } => {
	const nowHHMM = formatLocalTimeHHMM(now);
	const active = entries
		.filter(
			(e) =>
				!e.completed &&
				e.status !== 'COMPLETED' &&
				e.status !== 'SKIPPED' &&
				Boolean(e.title?.trim()),
		)
		.sort((a, b) => {
			const ta = a.time?.trim() || '99:99';
			const tb = b.time?.trim() || '99:99';
			if (ta !== tb) return ta.localeCompare(tb);
			return a.title.localeCompare(b.title);
		});

	const items: BriefingRoutineItem[] = active.slice(0, maxItems).map((e) => {
		const time = e.time?.trim() || undefined;
		const overdue = Boolean(time && time < nowHHMM);
		return {
			id: `${e.task_id}:${e.instance_id ?? e.date}`,
			title: e.title.trim(),
			...(time ? { time } : {}),
			overdue,
		};
	});
	return { items, total: active.length };
};

const isWaitingForOwner = (room: RoomInfo): boolean => {
	const state = (room.state ?? '').trim().toLowerCase();
	return (
		state === 'needs_answer' ||
		state === 'waiting' ||
		(room.questions?.length ?? 0) > 0 ||
		Boolean(room.active_dialog) ||
		Boolean(room.stuck?.trim())
	);
};

const pickRoomPreview = (
	room: RoomInfo,
	messages?: ChatMessage[],
): { preview: string; tsMs: number } => {
	const firstQ = room.questions?.[0]?.text?.trim();
	if (firstQ) {
		return { preview: firstQ, tsMs: room.last?.ts_ms ?? 0 };
	}
	const dialogQ = room.active_dialog?.question?.trim();
	if (dialogQ) {
		return { preview: dialogQ, tsMs: room.last?.ts_ms ?? 0 };
	}
	if (room.stuck?.trim()) {
		return { preview: room.stuck.trim(), tsMs: room.last?.ts_ms ?? 0 };
	}
	const lastAssistant =
		messages && messages.length > 0
			? [...messages]
					.reverse()
					.find(
						(m) =>
							!isOwnerMessage(m) &&
							m.author.kind !== 'system' &&
							Boolean(m.body_md?.trim()),
					)
			: undefined;
	if (lastAssistant) {
		return {
			preview: lastAssistant.body_md.trim(),
			tsMs: lastAssistant.ts_ms ?? 0,
		};
	}
	if (
		room.last &&
		!isOwnerMessage(room.last) &&
		room.last.author.kind !== 'system' &&
		room.last.body_md?.trim()
	) {
		return {
			preview: room.last.body_md.trim(),
			tsMs: room.last.ts_ms ?? 0,
		};
	}
	return { preview: '', tsMs: room.last?.ts_ms ?? 0 };
};

const extractBriefingAgentReplies = (
	rooms: RoomInfo[],
	unreadByRoom: Record<string, number>,
	messagesByRoom: Record<string, ChatMessage[]>,
	maxItems: number,
): { items: BriefingAgentReplyItem[]; total: number } => {
	const candidates: Array<{ item: BriefingAgentReplyItem; tsMs: number }> = [];

	for (const room of rooms) {
		if (room.room.kind !== 'session' && room.room.kind !== 'manager') continue;
		const key = roomKey(room.room);
		const waiting = isWaitingForOwner(room);
		const unreadCount = Math.max(
			unreadByRoom[key] ?? 0,
			room.plugin_unread ?? 0,
		);
		const hasFreshAssistantLast = Boolean(
			room.last &&
			!isOwnerMessage(room.last) &&
			room.last.author.kind !== 'system' &&
			room.last.fresh === true &&
			room.last.body_md?.trim(),
		);

		if (!waiting && unreadCount <= 0 && !hasFreshAssistantLast) continue;

		const { preview, tsMs } = pickRoomPreview(room, messagesByRoom[key]);
		const title =
			room.title?.trim() ||
			room.project?.trim() ||
			(room.room.kind === 'manager' ? 'Manager' : 'Agent session');

		candidates.push({
			tsMs,
			item: {
				roomKey: key,
				...(room.room.session ? { sessionId: room.room.session } : {}),
				title,
				...(room.agent ? { agent: room.agent } : {}),
				waiting,
				unreadCount,
				preview,
			},
		});
	}

	candidates.sort((a, b) => {
		if (a.item.waiting !== b.item.waiting) return a.item.waiting ? -1 : 1;
		if (a.item.unreadCount !== b.item.unreadCount)
			return b.item.unreadCount - a.item.unreadCount;
		return b.tsMs - a.tsMs;
	});

	return {
		items: candidates.slice(0, maxItems).map((c) => c.item),
		total: candidates.length,
	};
};

const greetingFor = (
	locale: VoiceBriefingLocale,
	timeOfDay: VoiceBriefingTimeOfDay,
): string => {
	if (locale === 'ru') {
		if (timeOfDay === 'morning') return 'Доброе утро.';
		if (timeOfDay === 'afternoon') return 'Добрый день.';
		return 'Добрый вечер.';
	}
	if (timeOfDay === 'morning') return 'Good morning.';
	if (timeOfDay === 'afternoon') return 'Good afternoon.';
	return 'Good evening.';
};

const buildSpokenScript = (params: {
	locale: VoiceBriefingLocale;
	timeOfDay: VoiceBriefingTimeOfDay;
	decisions: BriefingDecisionItem[];
	routines: BriefingRoutineItem[];
	agentReplies: BriefingAgentReplyItem[];
	totalDecisions: number;
	totalRoutines: number;
	totalAgentReplies: number;
	partialFailures: VoiceBriefingSource[];
}): string => {
	const {
		locale,
		timeOfDay,
		decisions,
		routines,
		agentReplies,
		totalDecisions,
		totalRoutines,
		totalAgentReplies,
		partialFailures,
	} = params;
	const greeting = greetingFor(locale, timeOfDay);
	const hasAnyItems =
		decisions.length > 0 || routines.length > 0 || agentReplies.length > 0;

	if (!hasAnyItems) {
		if (partialFailures.length > 0) {
			return locale === 'ru'
				? `${greeting} Не удалось загрузить часть источников дайджеста, других открытых пунктов сейчас нет.`
				: `${greeting} Some briefing sources could not be loaded, and no other items were found.`;
		}
		return locale === 'ru'
			? `${greeting} Всё чисто: открытых решений нет, невыполненных рутин на сегодня нет, новых ответов от агентов нет.`
			: `${greeting} All clear. No open decisions, no pending routines for today, and no unread agent replies.`;
	}

	const parts: string[] = [greeting];

	if (decisions.length > 0) {
		if (locale === 'ru') {
			parts.push(
				totalDecisions > decisions.length
					? `Открытых решений: ${totalDecisions}, главные ${decisions.length}.`
					: `Открытых решений: ${decisions.length}.`,
			);
			decisions.forEach((d, idx) => {
				const cleanTitle = sanitizeForSpeech(d.title) || 'Решение без названия';
				const rec = sanitizeForSpeech(d.recommendedOption, 50);
				const recPart = rec ? ` Рекомендуется: ${rec}.` : '';
				parts.push(`Номер ${idx + 1}: ${cleanTitle}.${recPart}`);
			});
		} else {
			parts.push(
				totalDecisions > decisions.length
					? `You have ${totalDecisions} open decisions. Top ${decisions.length}:`
					: `You have ${decisions.length} open ${decisions.length === 1 ? 'decision' : 'decisions'}.`,
			);
			decisions.forEach((d, idx) => {
				const cleanTitle = sanitizeForSpeech(d.title) || 'Untitled decision';
				const rec = sanitizeForSpeech(d.recommendedOption, 50);
				const recPart = rec ? ` Recommended: ${rec}.` : '';
				parts.push(`Number ${idx + 1}: ${cleanTitle}.${recPart}`);
			});
		}
	}

	if (routines.length > 0) {
		if (locale === 'ru') {
			parts.push(
				totalRoutines > routines.length
					? `Рутин на сегодня: ${totalRoutines}, ближайшие ${routines.length}.`
					: `Рутин на сегодня: ${routines.length}.`,
			);
			routines.forEach((r) => {
				const cleanTitle = sanitizeForSpeech(r.title) || 'Задача';
				const timePart = r.time ? ` в ${r.time}` : '';
				parts.push(`${cleanTitle}${timePart}.`);
			});
		} else {
			parts.push(
				totalRoutines > routines.length
					? `You have ${totalRoutines} routines remaining today. Next ${routines.length}:`
					: `You have ${routines.length} ${routines.length === 1 ? 'routine' : 'routines'} left today.`,
			);
			routines.forEach((r) => {
				const cleanTitle = sanitizeForSpeech(r.title) || 'Routine';
				const timePart = r.time ? ` at ${r.time}` : '';
				parts.push(`${cleanTitle}${timePart}.`);
			});
		}
	}

	if (agentReplies.length > 0) {
		if (locale === 'ru') {
			parts.push(
				totalAgentReplies > agentReplies.length
					? `Ответов агентов: ${totalAgentReplies}, важные ${agentReplies.length}.`
					: `Ответов агентов: ${agentReplies.length}.`,
			);
			agentReplies.forEach((a) => {
				const cleanTitle = sanitizeForSpeech(a.title, 50) || 'Агент';
				const cleanPreview = sanitizeForSpeech(
					a.preview,
					MAX_SPOKEN_PREVIEW_CHARS,
				);
				const statusCue = a.waiting ? 'ждёт ответа' : 'пишет';
				parts.push(
					cleanPreview
						? `${cleanTitle} ${statusCue}: ${cleanPreview}.`
						: `${cleanTitle} ${statusCue}.`,
				);
			});
		} else {
			parts.push(
				totalAgentReplies > agentReplies.length
					? `${totalAgentReplies} agent updates, top ${agentReplies.length}:`
					: `${agentReplies.length} agent ${agentReplies.length === 1 ? 'update' : 'updates'}.`,
			);
			agentReplies.forEach((a) => {
				const cleanTitle = sanitizeForSpeech(a.title, 50) || 'Agent';
				const cleanPreview = sanitizeForSpeech(
					a.preview,
					MAX_SPOKEN_PREVIEW_CHARS,
				);
				const statusCue = a.waiting ? 'is waiting on you' : 'replied';
				parts.push(
					cleanPreview
						? `${cleanTitle} ${statusCue}: ${cleanPreview}.`
						: `${cleanTitle} ${statusCue}.`,
				);
			});
		}
	}

	parts.push(
		locale === 'ru'
			? 'На этом дайджест завершён.'
			: 'That completes your briefing.',
	);

	return parts.join(' ').replace(/\.\./g, '.').replace(/\s+/g, ' ').trim();
};

const buildCallContext = (params: {
	locale: VoiceBriefingLocale;
	timeOfDay: VoiceBriefingTimeOfDay;
	decisions: BriefingDecisionItem[];
	routines: BriefingRoutineItem[];
	agentReplies: BriefingAgentReplyItem[];
	totalDecisions: number;
	totalRoutines: number;
	totalAgentReplies: number;
	rooms: RoomInfo[];
}): VoiceCallContext => {
	const {
		locale,
		timeOfDay,
		decisions,
		routines,
		agentReplies,
		totalDecisions,
		totalRoutines,
		totalAgentReplies,
		rooms,
	} = params;

	const introLine =
		locale === 'ru'
			? `[VOICE BRIEFING · ${timeOfDay}] Сразу зачитай короткий 60-секундный дайджест на русском без технических ID и разметки, затем предложи владельцу действовать голосом.`
			: `[VOICE BRIEFING · ${timeOfDay}] Immediately deliver a crisp 60-second spoken briefing without raw IDs or Markdown, then invite the owner to act hands-free by voice.`;

	const decisionLines: string[] = [
		`Decisions (${decisions.length}/${totalDecisions}):`,
	];
	if (decisions.length === 0) {
		decisionLines.push('- None');
	} else {
		decisions.forEach((d, idx) => {
			const cleanTitle = sanitizeForSpeech(d.title, 120) || d.title;
			const flags = [d.priority, d.blocking ? 'blocking' : '']
				.filter(Boolean)
				.join(', ');
			const rec = d.recommendedOption
				? ` | recommended: ${sanitizeForSpeech(d.recommendedOption, 60)}`
				: '';
			decisionLines.push(`#${idx + 1} [${flags}] ${cleanTitle}${rec}`);
		});
	}

	const routineLines: string[] = [
		`Today's Routines (${routines.length}/${totalRoutines}):`,
	];
	if (routines.length === 0) {
		routineLines.push('- None');
	} else {
		routines.forEach((r, idx) => {
			const cleanTitle = sanitizeForSpeech(r.title, 120) || r.title;
			const timePart = r.time
				? ` (${r.time}${r.overdue ? ', overdue' : ''})`
				: '';
			routineLines.push(`#${idx + 1} ${cleanTitle}${timePart}`);
		});
	}

	const replyLines: string[] = [
		`Agent Replies (${agentReplies.length}/${totalAgentReplies}):`,
	];
	if (agentReplies.length === 0) {
		replyLines.push('- None');
	} else {
		agentReplies.forEach((a, idx) => {
			const cleanTitle = sanitizeForSpeech(a.title, 60) || a.title;
			const cleanPreview = sanitizeForSpeech(a.preview, 120);
			const status = a.waiting
				? 'waiting'
				: a.unreadCount > 0
					? `${a.unreadCount} unread`
					: 'recent';
			replyLines.push(
				`#${idx + 1} ${cleanTitle} (${status})${cleanPreview ? `: ${cleanPreview}` : ''}`,
			);
		});
	}

	const chunkSectionLines = (
		sectionLines: string[],
		maxLen: number,
	): string[] => {
		const chunks: string[] = [];
		let cur = '';
		for (const rawLine of sectionLines) {
			const line =
				rawLine.length > maxLen ? `${rawLine.slice(0, maxLen - 1)}…` : rawLine;
			if (!cur) {
				cur = line;
			} else if (cur.length + 1 + line.length <= maxLen) {
				cur = `${cur}\n${line}`;
			} else {
				chunks.push(cur);
				cur = line;
			}
		}
		if (cur) chunks.push(cur);
		return chunks;
	};

	const maxEntryLen = VOICE_CONTEXT_MESSAGE_MAX_CHARS;
	const recentMessages: VoiceCallContextMessage[] = [];
	const pushSection = (sectionLines: string[]) => {
		for (const chunk of chunkSectionLines(sectionLines, maxEntryLen)) {
			recentMessages.push({ role: 'assistant', text: chunk });
		}
	};

	pushSection([introLine, '', ...decisionLines]);
	pushSection(routineLines);
	pushSection(replyLines);

	let totalChars = 0;
	const boundedMessages: VoiceCallContextMessage[] = [];
	for (const m of recentMessages) {
		if (totalChars + m.text.length > MAX_CALL_CONTEXT_CHARS) break;
		boundedMessages.push(m);
		totalChars += m.text.length;
	}

	const replySessionIds = new Set(
		agentReplies
			.map((a) => a.sessionId)
			.filter((id): id is string => Boolean(id)),
	);
	const sessionRooms = rooms.filter(
		(r) => r.room.kind === 'session' && Boolean(r.room.session?.trim()),
	);
	const prioritized = [
		...sessionRooms.filter((r) => replySessionIds.has(r.room.session!.trim())),
		...sessionRooms.filter(
			(r) =>
				!replySessionIds.has(r.room.session!.trim()) && r.state !== 'exited',
		),
		...sessionRooms.filter(
			(r) =>
				!replySessionIds.has(r.room.session!.trim()) && r.state === 'exited',
		),
	];
	const sessions: VoiceCallContextSession[] = prioritized
		.slice(0, MAX_CALL_CONTEXT_SESSIONS)
		.map((r) => ({
			id: r.room.session!.trim(),
			name: r.title?.trim() || r.room.session!.trim(),
			machine: r.room.machine,
			agent: r.agent ?? '',
			status: r.state ?? 'unknown',
		}));

	return {
		room_name: locale === 'ru' ? 'Голосовой дайджест' : 'Voice Briefing',
		room_kind: 'briefing',
		recent_messages: boundedMessages,
		...(sessions.length > 0 ? { sessions } : {}),
	};
};

const withSourceTimeout = <T>(
	task: (signal: AbortSignal) => Promise<T>,
	timeoutMs: number,
): Promise<T> => {
	const controller = new AbortController();
	let timer: ReturnType<typeof setTimeout> | null = null;
	const timeoutPromise = new Promise<never>((_, reject) => {
		timer = setTimeout(() => {
			controller.abort();
			reject(new Error('Briefing source timed out'));
		}, timeoutMs);
	});
	return Promise.race([task(controller.signal), timeoutPromise]).finally(() => {
		if (timer !== null) clearTimeout(timer);
	});
};

export async function buildVoiceBriefing(
	options: BuildVoiceBriefingOptions = {},
): Promise<VoiceBriefingResult> {
	const now = options.now ?? new Date();
	const locale = normalizeBriefingLocale(options.locale);
	const timeOfDay = getTimeOfDay(now);
	const maxItems = Math.max(
		1,
		Math.min(
			VOICE_BRIEFING_MAX_ITEMS,
			options.maxItems ?? VOICE_BRIEFING_MAX_ITEMS,
		),
	);
	const timeoutMs = Math.max(
		100,
		options.sourceTimeoutMs ?? DEFAULT_SOURCE_TIMEOUT_MS,
	);
	const todayStr = formatLocalDate(now);

	const loadDecisions = options.listDecisions ?? decisionsList;
	const loadRoutines =
		options.listTodayRoutines ??
		((dateStr: string, signal?: AbortSignal) =>
			fetchTodayRoutines(
				dateStr,
				options.routinesAuth,
				options.fetchImpl,
				signal,
			));
	const loadRooms =
		options.listRooms ??
		(options.rooms ? () => Promise.resolve(options.rooms!) : managerRooms);

	const [decisionsRes, routinesRes, roomsRes] = await Promise.allSettled([
		withSourceTimeout(() => loadDecisions(), timeoutMs),
		withSourceTimeout((signal) => loadRoutines(todayStr, signal), timeoutMs),
		withSourceTimeout(() => loadRooms(), timeoutMs),
	]);

	const partialFailures: VoiceBriefingSource[] = [];

	const rawDecisions =
		decisionsRes.status === 'fulfilled' && Array.isArray(decisionsRes.value)
			? decisionsRes.value
			: (partialFailures.push('decisions'), []);

	const rawRoutines =
		routinesRes.status === 'fulfilled' && Array.isArray(routinesRes.value)
			? routinesRes.value
			: (partialFailures.push('routines'), []);

	const rawRooms =
		roomsRes.status === 'fulfilled' && Array.isArray(roomsRes.value)
			? roomsRes.value
			: (partialFailures.push('agentReplies'), []);

	const decisionsData = extractBriefingDecisions(rawDecisions, maxItems);
	const routinesData = extractBriefingRoutines(rawRoutines, now, maxItems);
	const repliesData = extractBriefingAgentReplies(
		rawRooms,
		options.unreadByRoom ?? {},
		options.messagesByRoom ?? {},
		maxItems,
	);

	const isEmpty =
		decisionsData.items.length === 0 &&
		routinesData.items.length === 0 &&
		repliesData.items.length === 0 &&
		partialFailures.length === 0;

	const spokenScript = buildSpokenScript({
		locale,
		timeOfDay,
		decisions: decisionsData.items,
		routines: routinesData.items,
		agentReplies: repliesData.items,
		totalDecisions: decisionsData.total,
		totalRoutines: routinesData.total,
		totalAgentReplies: repliesData.total,
		partialFailures,
	});

	const callContext = buildCallContext({
		locale,
		timeOfDay,
		decisions: decisionsData.items,
		routines: routinesData.items,
		agentReplies: repliesData.items,
		totalDecisions: decisionsData.total,
		totalRoutines: routinesData.total,
		totalAgentReplies: repliesData.total,
		rooms: rawRooms,
	});

	return {
		generatedAtMs: now.getTime(),
		locale,
		timeOfDay,
		decisions: decisionsData.items,
		routines: routinesData.items,
		agentReplies: repliesData.items,
		totalDecisions: decisionsData.total,
		totalRoutines: routinesData.total,
		totalAgentReplies: repliesData.total,
		isEmpty,
		spokenScript,
		callContext,
		partialFailures,
	};
}
