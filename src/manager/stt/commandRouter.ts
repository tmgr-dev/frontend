import { normalizeTechTerms } from './techNormalize';

export interface RoomMatchCandidate {
	key: string;
	title: string;
	slug?: string;
	agent?: string;
	machine?: string;
}

export type VoiceCommand =
	| { kind: 'scroll-down' }
	| { kind: 'scroll-up' }
	| { kind: 'scroll-bottom' }
	| { kind: 'scroll-top' }
	| { kind: 'expand-last' }
	| { kind: 'close-modal' }
	| { kind: 'next-chat' }
	| { kind: 'prev-chat' }
	| { kind: 'next-unread' }
	| { kind: 'next-questions' }
	| { kind: 'switch-room'; roomKey: string; roomTitle: string }
	| { kind: 'room-not-found'; query: string; ambiguous?: boolean }
	| { kind: 'combo-say'; roomKey: string; roomTitle: string; text: string }
	| { kind: 'send' }
	| { kind: 'clear-draft' }
	| { kind: 'rewrite' }
	| { kind: 'replace-draft'; from: string; to: string }
	| { kind: 'undo-last' }
	| { kind: 'cancel' }
	| { kind: 'read-aloud' }
	| { kind: 'stop-speaking' }
	| { kind: 'show-questions' }
	| { kind: 'drop-all-questions' }
	| { kind: 'open-artifacts' }
	| { kind: 'stop-agent' }
	| { kind: 'confirm-stop-agent' }
	| { kind: 'cancel-stop-agent' }
	| { kind: 'dictate'; text: string };

export interface RouteOptions {
	rooms: RoomMatchCandidate[];
	pendingConfirmation?: 'stop-agent' | null;
	techNormalize?: boolean;
}

const stripEdgePunctuation = (s: string): string =>
	s
		.trim()
		.replace(/^[.,!?;:«»"'`—–\-\s]+|[.,!?;:«»"'`—–\-\s]+$/gu, '')
		.replace(/\s+/g, ' ');

const canonical = (s: string): string =>
	stripEdgePunctuation(s).toLowerCase().replace(/ё/g, 'е');

const RU_TO_LAT: Record<string, string> = {
	а: 'a',
	б: 'b',
	в: 'v',
	г: 'g',
	д: 'd',
	е: 'e',
	ж: 'zh',
	з: 'z',
	и: 'i',
	й: 'y',
	к: 'k',
	л: 'l',
	м: 'm',
	н: 'n',
	о: 'o',
	п: 'p',
	р: 'r',
	с: 's',
	т: 't',
	у: 'u',
	ф: 'f',
	х: 'h',
	ц: 'ts',
	ч: 'ch',
	ш: 'sh',
	щ: 'sch',
	ъ: '',
	ы: 'y',
	ь: '',
	э: 'e',
	ю: 'yu',
	я: 'ya',
};

const foldSearch = (s: string): string => {
	const lowered = canonical(s);
	let out = '';
	for (const ch of lowered) {
		out += RU_TO_LAT[ch] ?? ch;
	}
	return out.replace(/[^a-z0-9]+/g, ' ').trim();
};

const levenshtein = (a: string, b: string): number => {
	const m = a.length;
	const n = b.length;
	if (m === 0) return n;
	if (n === 0) return m;
	let prev = Array.from({ length: n + 1 }, (_, i) => i);
	for (let i = 1; i <= m; i++) {
		const curr = [i];
		for (let j = 1; j <= n; j++) {
			const cost = a[i - 1] === b[j - 1] ? 0 : 1;
			curr[j] = Math.min(curr[j - 1] + 1, prev[j] + 1, prev[j - 1] + cost);
		}
		prev = curr;
	}
	return prev[n];
};

const tokenMatches = (qt: string, ct: string): boolean => {
	if (ct === qt || ct.startsWith(qt) || ct.includes(qt)) return true;
	if (qt.length >= 4 && ct.length >= 4) {
		const maxDist = qt.length >= 6 ? 2 : 1;
		return levenshtein(qt, ct) <= maxDist;
	}
	if (
		qt.length >= 3 &&
		ct.length >= 3 &&
		qt.slice(0, 2) === ct.slice(0, 2) &&
		levenshtein(qt, ct) <= 2
	) {
		return true;
	}
	return false;
};

const scoreRoomMatch = (
	query: string,
	candidate: RoomMatchCandidate,
): number => {
	const q = foldSearch(query);
	if (!q) return 0;
	const fields = [
		candidate.title,
		candidate.slug ?? '',
		candidate.agent ?? '',
		candidate.machine ?? '',
	]
		.map(foldSearch)
		.filter(Boolean);
	if (!fields.length) return 0;
	const combined = fields.join(' ');
	let best = 0;
	for (const field of fields) {
		if (field === q) best = Math.max(best, 100);
		else if (field.startsWith(q)) best = Math.max(best, 85);
		else if (field.includes(q) && q.length >= 2) best = Math.max(best, 72);
	}
	const qTokens = q.split(' ').filter((t) => t.length >= 2);
	if (qTokens.length > 0) {
		const cTokens = combined.split(' ').filter(Boolean);
		let matched = 0;
		for (const qt of qTokens) {
			if (cTokens.some((ct) => tokenMatches(qt, ct))) {
				matched += 1;
			}
		}
		if (matched === qTokens.length) {
			best = Math.max(best, 65 + Math.min(20, qTokens.length * 5));
		} else if (matched > 0) {
			best = Math.max(best, Math.round((matched / qTokens.length) * 55));
		}
	}
	return best;
};

export const matchRoom = (
	query: string,
	rooms: RoomMatchCandidate[],
): { room: RoomMatchCandidate } | { ambiguous: boolean } => {
	const scored = rooms
		.map((room) => ({ room, score: scoreRoomMatch(query, room) }))
		.filter((item) => item.score >= 55)
		.sort((a, b) => b.score - a.score);
	if (!scored.length) return { ambiguous: false };
	if (scored.length > 1 && scored[0].score - scored[1].score < 8) {
		return { ambiguous: true };
	}
	return { room: scored[0].room };
};

const EXACT_COMMANDS: Array<[Set<string>, VoiceCommand['kind']]> = [
	[
		new Set([
			'вниз',
			'прокрути вниз',
			'листай вниз',
			'скролл вниз',
			'scroll down',
			'page down',
		]),
		'scroll-down',
	],
	[
		new Set([
			'вверх',
			'прокрути вверх',
			'листай вверх',
			'скролл вверх',
			'scroll up',
			'page up',
		]),
		'scroll-up',
	],
	[
		new Set([
			'в самый низ',
			'в конец',
			'прокрути вниз до конца',
			'scroll to bottom',
			'go to bottom',
			'bottom',
		]),
		'scroll-bottom',
	],
	[
		new Set([
			'в начало',
			'в самый верх',
			'прокрути в начало',
			'scroll to top',
			'go to top',
			'top',
		]),
		'scroll-top',
	],
	[
		new Set([
			'разверни ответ',
			'разверни последнее',
			'открой ответ',
			'expand last',
			'expand reply',
			'expand message',
		]),
		'expand-last',
	],
	[
		new Set([
			'закрой',
			'закрыть',
			'закрой окно',
			'close',
			'close modal',
			'close dialog',
			'close popover',
		]),
		'close-modal',
	],
	[
		new Set([
			'следующий чат',
			'следующая комната',
			'дальше',
			'next chat',
			'next room',
		]),
		'next-chat',
	],
	[
		new Set([
			'предыдущий чат',
			'предыдущая комната',
			'previous chat',
			'prev chat',
			'previous room',
		]),
		'prev-chat',
	],
	[
		new Set([
			'где непрочитанные',
			'непрочитанные',
			'следующий непрочитанный',
			'next unread',
			'unread',
		]),
		'next-unread',
	],
	[
		new Set([
			'где вопросы',
			'следующий вопрос',
			'чаты с вопросами',
			'next questions',
			'next question',
		]),
		'next-questions',
	],
	[
		new Set([
			'отправь',
			'отправить',
			'поехали',
			'отправляй',
			'да отправляй',
			'да отправь',
			'да отправить',
			'подтверждаю',
			'send',
			'send it',
			'send message',
			'confirm',
			'yes send',
			'go ahead',
		]),
		'send',
	],
	[
		new Set([
			'очисти',
			'сотри',
			'очисти черновик',
			'сотри все',
			'clear draft',
			'clear',
		]),
		'clear-draft',
	],
	[
		new Set(['перепиши', 'начни заново', 'заново', 'start over', 'rewrite']),
		'rewrite',
	],
	[
		new Set([
			'удали последнее',
			'отмени последнее',
			'сотри последнее',
			'undo last',
			'undo',
		]),
		'undo-last',
	],
	[new Set(['отмена', 'отменить', 'cancel', 'abort']), 'cancel'],
	[
		new Set([
			'прочитай ответ',
			'прочитай',
			'озвучь ответ',
			'озвучь',
			'read aloud',
			'read reply',
			'read last',
		]),
		'read-aloud',
	],
	[
		new Set([
			'тише',
			'стоп голос',
			'хватит читать',
			'замолчи',
			'stop speaking',
			'stop reading',
			'be quiet',
			'mute voice',
		]),
		'stop-speaking',
	],
	[
		new Set([
			'покажи вопросы',
			'открой вопросы',
			'show questions',
			'open questions',
		]),
		'show-questions',
	],
	[
		new Set([
			'дропни все вопросы',
			'сбрось все вопросы',
			'удали все вопросы',
			'забудь все вопросы',
			'drop all questions',
			'dismiss all questions',
			'clear all questions',
		]),
		'drop-all-questions',
	],
	[
		new Set([
			'открой артефакты',
			'покажи артефакты',
			'артефакты',
			'open artifacts',
			'show artifacts',
		]),
		'open-artifacts',
	],
	[
		new Set([
			'останови агента',
			'остановить агента',
			'стоп агент',
			'stop agent',
			'stop session',
		]),
		'stop-agent',
	],
];

const CONFIRM_YES = new Set([
	'да',
	'подтверждаю',
	'подтверди',
	'останови',
	'yes',
	'confirm',
	'stop',
]);

const CONFIRM_NO = new Set([
	'нет',
	'отмена',
	'отменить',
	'не надо',
	'no',
	'cancel',
]);

const COMBO_PATTERNS: RegExp[] = [
	/^в\s+(?:чат\s+)?(.+?)\s+(?:напиши|скажи|отправь)\s+(.+)$/iu,
	/^in\s+(?:chat\s+|room\s+)?(.+?)\s+(?:say|write|send)\s+(.+)$/iu,
];

const REPLACE_PATTERNS: RegExp[] = [
	/^(?:замени|поправь|исправь)\s+(.+?)\s+на\s+(.+)$/iu,
	/^replace\s+(.+?)\s+with\s+(.+)$/iu,
];

const SWITCH_PATTERNS: RegExp[] = [
	/^(?:открой|переключи\s+на|переключись\s+на|переключи|перейди\s+в|перейди\s+на|перейди)\s+(?:чат\s+)?(.+)$/iu,
	/^(?:open|switch\s+to|switch|go\s+to)\s+(?:chat\s+|room\s+)?(.+)$/iu,
];

export const routeVoiceInput = (
	rawText: string,
	options: RouteOptions,
): VoiceCommand => {
	const trimmed = rawText.trim();
	const norm = canonical(trimmed);
	if (!norm) return { kind: 'dictate', text: '' };

	if (options.pendingConfirmation === 'stop-agent') {
		if (CONFIRM_YES.has(norm)) return { kind: 'confirm-stop-agent' };
		if (CONFIRM_NO.has(norm)) return { kind: 'cancel-stop-agent' };
	}

	for (const [phrases, kind] of EXACT_COMMANDS) {
		if (phrases.has(norm)) {
			return { kind } as VoiceCommand;
		}
	}

	const cleaned = stripEdgePunctuation(trimmed);
	for (const re of REPLACE_PATTERNS) {
		const m = re.exec(cleaned);
		if (!m) continue;
		const from = stripEdgePunctuation(m[1]);
		const rawTo = stripEdgePunctuation(m[2]);
		const to = options.techNormalize ? normalizeTechTerms(rawTo) : rawTo;
		if (from) {
			return { kind: 'replace-draft', from, to };
		}
	}
	for (const re of COMBO_PATTERNS) {
		const m = re.exec(cleaned);
		if (!m) continue;
		const roomQuery = m[1].trim();
		const body = options.techNormalize
			? normalizeTechTerms(m[2].trim())
			: m[2].trim();
		const matched = matchRoom(roomQuery, options.rooms);
		if ('room' in matched) {
			return {
				kind: 'combo-say',
				roomKey: matched.room.key,
				roomTitle: matched.room.title,
				text: body,
			};
		}
		return {
			kind: 'room-not-found',
			query: roomQuery,
			ambiguous: matched.ambiguous,
		};
	}

	for (const re of SWITCH_PATTERNS) {
		const m = re.exec(cleaned);
		if (!m) continue;
		const roomQuery = m[1].trim();
		const matched = matchRoom(roomQuery, options.rooms);
		if ('room' in matched) {
			return {
				kind: 'switch-room',
				roomKey: matched.room.key,
				roomTitle: matched.room.title,
			};
		}
		return {
			kind: 'room-not-found',
			query: roomQuery,
			ambiguous: matched.ambiguous,
		};
	}

	const text = options.techNormalize ? normalizeTechTerms(trimmed) : trimmed;
	return { kind: 'dictate', text };
};
