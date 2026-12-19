import { dayKey, formatDay, isGrouped } from './components/viewHelpers';
import { isMentionStateRow } from './mentions';
import { roomKey, type ChatMessage } from './types';

export interface MessageRow {
	message: ChatMessage;
	day?: string;
	replyTo?: ChatMessage;
	grouped: boolean;
}

const ECHO_CLOCK_SKEW_MS = 30_000;
const ECHO_WINDOW_MS = 600_000;
// eslint-disable-next-line no-control-regex
const STRIP_CONTROLS = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g;

const normalizeUserTurn = (text: string): string =>
	text
		.replace(STRIP_CONTROLS, '')
		.trim()
		.split('\n')
		.map((line) => line.trim().replace(/\s+/g, ' '))
		.join('\n');

const isSessionUserTurn = (m: ChatMessage): boolean =>
	m.kind === 'text' &&
	m.room.kind === 'session' &&
	m.author.kind === 'session' &&
	m.user_turn === true;

const isAssistantTurn = (m: ChatMessage): boolean =>
	m.author.kind === 'manager' || (m.author.kind === 'session' && !m.user_turn);

const dropEchoedUserTurns = (messages: ChatMessage[]): ChatMessage[] => {
	type OwnerEntry = { tsMs: number; norm: string; matched: boolean };
	type EchoEntry = { idx: number; tsMs: number; norm: string };
	type Segment = { owners: OwnerEntry[]; echoes: EchoEntry[] };

	const dropped = new Set<number>();
	const segments = new Map<string, Segment>();

	const flush = (seg: Segment) => {
		for (const echo of seg.echoes) {
			const hit = seg.owners.find(
				(o) =>
					!o.matched &&
					o.norm === echo.norm &&
					echo.tsMs >= o.tsMs - ECHO_CLOCK_SKEW_MS &&
					echo.tsMs <= o.tsMs + ECHO_WINDOW_MS,
			);
			if (hit) {
				hit.matched = true;
				dropped.add(echo.idx);
			}
		}
	};

	for (let i = 0; i < messages.length; i += 1) {
		const m = messages[i];
		const rk = roomKey(m.room);
		if (isAssistantTurn(m)) {
			const seg = segments.get(rk);
			if (seg) {
				flush(seg);
				segments.delete(rk);
			}
			continue;
		}
		if (
			m.kind === 'text' &&
			m.author.kind === 'owner' &&
			m.room.kind === 'session'
		) {
			const norm = normalizeUserTurn(m.body_md);
			if (!norm) continue;
			let seg = segments.get(rk);
			if (!seg) {
				seg = { owners: [], echoes: [] };
				segments.set(rk, seg);
			}
			seg.owners.push({ tsMs: m.ts_ms, norm, matched: false });
		} else if (isSessionUserTurn(m)) {
			const norm = normalizeUserTurn(m.body_md);
			if (!norm) continue;
			let seg = segments.get(rk);
			if (!seg) {
				seg = { owners: [], echoes: [] };
				segments.set(rk, seg);
			}
			seg.echoes.push({ idx: i, tsMs: m.ts_ms, norm });
		}
	}
	for (const seg of segments.values()) flush(seg);

	if (!dropped.size) return messages;
	return messages.filter((_, i) => !dropped.has(i));
};

export const buildRows = (
	messages: ChatMessage[],
	now: number,
	labels: { today: string; yesterday: string },
): MessageRow[] => {
	const byId = new Map(messages.map((m) => [m.id, m]));
	const shown = dropEchoedUserTurns(
		messages.filter((m) => !isMentionStateRow(m)),
	);
	return shown.map((message, i) => {
		const prev = shown[i - 1];
		const newDay = !prev || dayKey(prev.ts_ms) !== dayKey(message.ts_ms);
		return {
			message,
			day: newDay ? formatDay(message.ts_ms, now, labels) : undefined,
			replyTo: message.reply_to ? byId.get(message.reply_to) : undefined,
			grouped: isGrouped(prev, message),
		};
	});
};
