import {
	BROWSER_ALIASES,
	EDITOR_ALIASES,
	type OpenBrowserId,
	type OpenEditorId,
} from '../openInApp';
import { parsePromiseUtterance } from './promiseParser';
import { normalizeTechTerms } from './techNormalize';

export interface RoomMatchCandidate {
	key: string;
	title: string;
	slug?: string;
	agent?: string;
	machine?: string;
	machineId?: string;
	cwd?: string;
	lastActivityMs?: number;
}

export type VoiceCommand =
	| { kind: 'scroll-down' }
	| { kind: 'scroll-up' }
	| { kind: 'scroll-bottom' }
	| { kind: 'scroll-top' }
	| { kind: 'scroll-prev-message' }
	| { kind: 'scroll-next-message' }
	| { kind: 'auto-scroll-start' }
	| { kind: 'auto-scroll-faster' }
	| { kind: 'auto-scroll-slower' }
	| { kind: 'auto-scroll-stop' }
	| { kind: 'expand-last' }
	| { kind: 'close-modal' }
	| { kind: 'next-chat' }
	| { kind: 'prev-chat' }
	| { kind: 'first-chat' }
	| { kind: 'last-chat' }
	| { kind: 'next-unread' }
	| { kind: 'next-questions' }
	| { kind: 'switch-room'; roomKey: string; roomTitle: string }
	| { kind: 'room-not-found'; query: string; ambiguous?: boolean }
	| { kind: 'combo-say'; roomKey: string; roomTitle: string; text: string }
	| { kind: 'send' }
	| { kind: 'clear-draft' }
	| { kind: 'delete-last-sentence' }
	| { kind: 'delete-last-paragraph' }
	| { kind: 'polish-draft' }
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
	| { kind: 'sleep' }
	| { kind: 'walk-start' }
	| { kind: 'insert-newline' }
	| { kind: 'insert-paragraph' }
	| { kind: 'cursor-start' }
	| { kind: 'cursor-end' }
	| { kind: 'insert-after-word'; word: string; text: string }
	| { kind: 'reply-to-fragment'; query: string }
	| { kind: 'copy-message'; which: 'last' | 'previous'; plain: boolean }
	| { kind: 'copy-code'; which: 'first' | 'last' | number }
	| {
			kind: 'promise-routine';
			original: string;
			title: string;
			date: string;
			time: string;
	  }
	| { kind: 'numbers-show' }
	| { kind: 'numbers-hide' }
	| { kind: 'number-open'; n: number }
	| { kind: 'number-reply'; n: number }
	| { kind: 'number-copy'; n: number }
	| {
			kind: 'open-link';
			app: OpenBrowserId | null;
			which: 'last' | 'previous';
			scope?: 'this';
			unknownApp?: string;
	  }
	| {
			kind: 'open-path';
			app: 'finder' | OpenEditorId | null;
			scope: 'file' | 'folder' | 'this';
			unknownApp?: string;
	  }
	| { kind: 'dictate'; text: string }
	| { kind: 'dictate-and-send'; text: string };

export interface RouteOptions {
	rooms: RoomMatchCandidate[];
	pendingConfirmation?: 'stop-agent' | null;
	pendingAction?: boolean;
	autoScrollActive?: boolean;
	techNormalize?: boolean;
	customSleepPhrases?: string[];
	customSendPhrases?: string[];
	numbersActive?: boolean;
	now?: Date;
}

export interface WakeMatchResult {
	matched: boolean;
	phrase: string;
	remainder: string;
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

const ROOM_VOICE_ALIASES: Array<[RegExp, string]> = [
	[/(^|\s)(?:кодекс[ауео]?м?|кодэкс[ауео]?м?)(?=$|\s)/giu, '$1codex'],
	[/(^|\s)(?:клод[ауео]?м?|клауд[ауео]?м?)(?=$|\s)/giu, '$1claude'],
	[/(^|\s)(?:байпасс?[ауео]?м?)(?=$|\s)/giu, '$1bypass'],
	[/(^|\s)(?:антигравити|эй\s+джи\s+вай|аги|эджи)(?=$|\s)/giu, '$1agy'],
	[/(^|\s)(?:ти\s+эм\s+джи\s+ар|тиэмджиар|тмгр|тмг|нгр)(?=$|\s)/giu, '$1tmgr'],
	[/(^|\s)(?:десктоп[ауео]?м?)(?=$|\s)/giu, '$1desktop'],
	[/(^|\s)(?:мобайл[ауео]?м?)(?=$|\s)/giu, '$1mobile'],
	[/(^|\s)(?:спарк[ауео]?м?)(?=$|\s)/giu, '$1spark'],
	[/(^|\s)(?:студио|студи[яиюей])(?=$|\s)/giu, '$1studio'],
	[/(^|\s)(?:опен\s*код[ауео]?м?)(?=$|\s)/giu, '$1opencode'],
	[/(^|\s)(?:курсор[ауео]?м?)(?=$|\s)/giu, '$1cursor'],
	[/(^|\s)(?:фронт[еэ]нд[ауео]?м?|фронт)(?=$|\s)/giu, '$1frontend'],
	[/(^|\s)(?:б[еэ]кенд[ауео]?м?|б[еэ]к)(?=$|\s)/giu, '$1backend'],
	[/(^|\s)(?:менеджер[ауео]?м?)(?=$|\s)/giu, '$1manager'],
];

const ROOM_QUERY_STOPWORDS = new Set([
	'чат',
	'чатик',
	'чата',
	'чате',
	'комнату',
	'комната',
	'комнате',
	'сессию',
	'сессия',
	'сессии',
	'проект',
	'проекта',
	'проекте',
	'на',
	'в',
	'во',
	'с',
	'со',
	'из',
	'к',
	'по',
	'машине',
	'машины',
	'машина',
	'машину',
	'пожалуйста',
	'плиз',
	'мне',
	'тут',
	'этот',
	'эту',
	'chat',
	'room',
	'session',
	'project',
	'on',
	'in',
	'from',
	'to',
	'with',
	'machine',
	'please',
	'the',
	'my',
]);

const applyRoomAliases = (s: string): string => {
	let out = normalizeTechTerms(canonical(s));
	for (const [re, replacement] of ROOM_VOICE_ALIASES) {
		out = out.replace(re, replacement);
	}
	return out;
};

const stripRoomStopwords = (s: string): string => {
	const words = canonical(s).split(/\s+/).filter(Boolean);
	const filtered = words.filter((w) => !ROOM_QUERY_STOPWORDS.has(w));
	return (filtered.length > 0 ? filtered : words).join(' ');
};

const phoneticFold = (token: string): string =>
	token
		.replace(/ks/g, 'x')
		.replace(/ph/g, 'f')
		.replace(/ck/g, 'k')
		.replace(/c/g, 'k')
		.replace(/[yj]/g, 'i')
		.replace(/(.)\1+/g, '$1');

const foldSearch = (s: string): string => {
	const lowered = applyRoomAliases(s);
	let out = '';
	for (const ch of lowered) {
		out += RU_TO_LAT[ch] ?? ch;
	}
	return out.replace(/[^a-z0-9]+/g, ' ').trim();
};

const basenameOf = (p: string): string => {
	const parts = p.replace(/[\\/]+$/, '').split(/[\\/]/);
	return parts[parts.length - 1] ?? '';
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
	const qp = phoneticFold(qt);
	const cp = phoneticFold(ct);
	if (qp.length >= 2 && (cp === qp || cp.startsWith(qp))) return true;
	if (qt.length >= 4 && ct.length >= 4) {
		const maxDist = qt.length >= 6 ? 2 : 1;
		if (levenshtein(qt, ct) <= maxDist || levenshtein(qp, cp) <= maxDist) {
			return true;
		}
	}
	if (
		qt.length >= 3 &&
		ct.length >= 3 &&
		(qt.slice(0, 2) === ct.slice(0, 2) || qp.slice(0, 2) === cp.slice(0, 2)) &&
		Math.min(levenshtein(qt, ct), levenshtein(qp, cp)) <= 2
	) {
		return true;
	}
	return false;
};

const scoreRoomMatch = (
	query: string,
	candidate: RoomMatchCandidate,
): number => {
	const cleanedQuery = stripRoomStopwords(query);
	const q = foldSearch(cleanedQuery);
	if (!q) return 0;
	const fields = [
		candidate.title,
		candidate.slug ?? '',
		candidate.agent ?? '',
		candidate.machine ?? '',
		candidate.machineId ?? '',
		candidate.cwd ? basenameOf(candidate.cwd) : '',
	]
		.map(foldSearch)
		.filter(Boolean);
	if (!fields.length) return 0;
	const machineField = foldSearch(
		`${candidate.machine ?? ''} ${candidate.machineId ?? ''}`,
	);
	const machineTokens = machineField ? machineField.split(' ') : [];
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
		let exactCount = 0;
		let machineMatched = false;
		for (const qt of qTokens) {
			if (cTokens.some((ct) => tokenMatches(qt, ct))) {
				matched += 1;
				if (
					cTokens.some(
						(ct) => ct === qt || phoneticFold(ct) === phoneticFold(qt),
					)
				) {
					exactCount += 1;
				}
				if (machineTokens.some((mt) => tokenMatches(qt, mt))) {
					machineMatched = true;
				}
			}
		}
		if (matched === qTokens.length) {
			const multiBonus = Math.min(20, qTokens.length * 6);
			const exactBonus = exactCount === qTokens.length ? 8 : 0;
			const machineBonus = machineMatched && qTokens.length > 1 ? 10 : 0;
			best = Math.max(best, 65 + multiBonus + exactBonus + machineBonus);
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
			'страницу вниз',
			'на страницу вниз',
			'страница вниз',
			'прокрути страницу вниз',
			'листай страницу вниз',
			'scroll page down',
			'page down',
		]),
		'scroll-down',
	],
	[
		new Set([
			'страницу вверх',
			'на страницу вверх',
			'страница вверх',
			'прокрути страницу вверх',
			'листай страницу вверх',
			'scroll page up',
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
			'вверх',
			'наверх',
			'прокрути вверх',
			'листай вверх',
			'скролл вверх',
			'scroll up',
			'вверх на одно сообщение',
			'предыдущее сообщение',
			'начало сообщения',
			'previous message',
			'up one message',
		]),
		'scroll-prev-message',
	],
	[
		new Set([
			'вниз',
			'прокрути вниз',
			'листай вниз',
			'скролл вниз',
			'scroll down',
			'вниз на одно сообщение',
			'следующее сообщение',
			'next message',
			'down one message',
		]),
		'scroll-next-message',
	],
	[
		new Set([
			'крути вниз потихонечку',
			'крути вниз потихоньку',
			'читаю сообщение',
			'медленно вниз',
			'прокручивай медленно',
			'медленно листай',
			'скролль медленно',
			'листай медленно',
			'читаю',
			'автопрокрутка',
			'scroll slowly',
			'auto scroll',
		]),
		'auto-scroll-start',
	],
	[new Set(['быстрее', 'faster']), 'auto-scroll-faster'],
	[new Set(['медленнее', 'slower']), 'auto-scroll-slower'],
	[
		new Set([
			'стоп скролл',
			'хватит крутить',
			'останови прокрутку',
			'stop scrolling',
		]),
		'auto-scroll-stop',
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
			'давай следующий чат',
			'чат ниже',
			'следующий час',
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
			'давай предыдущий чат',
			'чат выше',
			'предыдущая комната',
			'previous chat',
			'prev chat',
			'previous room',
		]),
		'prev-chat',
	],
	[
		new Set([
			'первый чат',
			'самый первый чат',
			'верхний чат',
			'давай самый первый чат',
			'first chat',
		]),
		'first-chat',
	],
	[
		new Set([
			'последний чат',
			'самый последний чат',
			'нижний чат',
			'давай самый последний чат',
			'last chat',
		]),
		'last-chat',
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
			'отправлять',
			'управить',
			'оправить',
			'попрать',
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
			'i pray',
			'appraise',
		]),
		'send',
	],
	[
		new Set([
			'очисти',
			'сотри',
			'очисти черновик',
			'сотри все',
			'очистить инпут',
			'очистить input',
			'очисти инпут',
			'очисти input',
			'очистить поле ввода',
			'очисти поле ввода',
			'очистить поле',
			'очистить поле вода',
			'удали все в инпуте',
			'удали всё в инпуте',
			'удали все из инпута',
			'удали всё из инпута',
			'очисти все в инпуте',
			'clear draft',
			'clear input',
			'clear field',
			'clear text',
			'clear all in input',
			'delete all in input',
			'clear',
		]),
		'clear-draft',
	],
	[
		new Set([
			'удали последнее предложение',
			'удали последнее предложение в инпуте',
			'убери последнее предложение',
			'delete last sentence',
			'remove last sentence',
		]),
		'delete-last-sentence',
	],
	[
		new Set([
			'удали последний абзац',
			'удали последний абзац в инпуте',
			'убери последний абзац',
			'delete last paragraph',
			'remove last paragraph',
		]),
		'delete-last-paragraph',
	],
	[
		new Set([
			'отредактируй',
			'отредактируй текст',
			'причеши',
			'причеши текст',
			'polish',
			'polish text',
		]),
		'polish-draft',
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
			'открой артефакт',
			'покажи артефакт',
			'артефакт',
			'open artifacts',
			'show artifacts',
			'open artifact',
			'show artifact',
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
	[
		new Set([
			'пауза',
			'pausa',
			'pauza',
			'подожди',
			'не слушай',
			'усни',
			'спящий режим',
			'стоп слушай',
			'отдыхай',
			'тихо',
			'pause',
			'standby',
			'sleep',
			'stop listening',
			'go to sleep',
		]),
		'sleep',
	],
];

const WALK_START_PHRASES = new Set([
	'режим разговора',
	'включи режим разговора',
	'включи режим прогулки',
	'режим прогулки',
	'walk mode',
	'start walk mode',
	'conversation mode',
]);

const BUILTIN_WAKE_PHRASES: readonly string[] = [
	'тмгр',
	'ти эм джи ар',
	'тмг',
	'нгр',
	'т м г р',
	'давай продолжим работу',
	'давай продолжим',
	'продолжим работу',
	'продолжаем работу',
	'продолжаем',
	'проснись',
	'слушай',
	'эй тмгр',
	'эй менеджер',
	'tmgr',
	't m g r',
	'hey tmgr',
	'wake up',
	'resume',
	"let's continue",
	'continue working',
	'start listening',
];

const WORD_TOKEN_RE = /[\p{L}\p{N}'’]+/gu;
const HAS_ALNUM_RE = /[\p{L}\p{N}]/u;
const LEADING_SEP_RE = /^[.,!?;:«»"'`—–\-\s]+/u;

interface IndexedToken {
	norm: string;
	end: number;
}

const normalizeToken = (raw: string): string =>
	raw.toLowerCase().replace(/ё/g, 'е').replace(/['’]/g, '');

const tokenizeIndexed = (text: string): IndexedToken[] => {
	const out: IndexedToken[] = [];
	WORD_TOKEN_RE.lastIndex = 0;
	let m: RegExpExecArray | null;
	while ((m = WORD_TOKEN_RE.exec(text)) !== null) {
		const norm = normalizeToken(m[0]);
		if (norm) {
			out.push({ norm, end: m.index + m[0].length });
		}
	}
	return out;
};

export const parseCustomPhrases = (
	raw: string | undefined | null,
): string[] => {
	if (!raw) return [];
	const seen = new Set<string>();
	const out: string[] = [];
	for (const part of raw.split(/[,;\n]+/)) {
		const trimmed = stripEdgePunctuation(part);
		const key = canonical(trimmed);
		if (!key || seen.has(key)) continue;
		seen.add(key);
		out.push(trimmed);
	}
	return out;
};

const BUILTIN_FOCUS_PHRASES: readonly string[] = [
	'эй менеджер',
	'hey manager',
	'тмгр фокус',
];

const matchPrefixPhrase = (
	rawText: string,
	phrases: readonly string[],
): WakeMatchResult => {
	const inputTokens = tokenizeIndexed(rawText);
	if (inputTokens.length === 0) {
		return { matched: false, phrase: '', remainder: '' };
	}

	const candidates: Array<{ phrase: string; tokens: string[] }> = [];
	const seen = new Set<string>();
	for (const phrase of phrases) {
		const tokens = tokenizeIndexed(phrase).map((t) => t.norm);
		if (tokens.length === 0) continue;
		const key = tokens.join(' ');
		if (seen.has(key)) continue;
		seen.add(key);
		candidates.push({ phrase: phrase.trim(), tokens });
	}
	candidates.sort(
		(a, b) =>
			b.tokens.length - a.tokens.length || b.phrase.length - a.phrase.length,
	);

	for (const candidate of candidates) {
		if (inputTokens.length < candidate.tokens.length) continue;
		let ok = true;
		for (let i = 0; i < candidate.tokens.length; i++) {
			if (inputTokens[i].norm !== candidate.tokens[i]) {
				ok = false;
				break;
			}
		}
		if (!ok) continue;
		const endIdx = inputTokens[candidate.tokens.length - 1].end;
		const after = rawText.slice(endIdx).replace(LEADING_SEP_RE, '').trim();
		const remainder = HAS_ALNUM_RE.test(after) ? after : '';
		return { matched: true, phrase: candidate.phrase, remainder };
	}

	return { matched: false, phrase: '', remainder: '' };
};

export const matchWakePhrase = (
	rawText: string,
	customWakePhrases?: string[],
): WakeMatchResult =>
	matchPrefixPhrase(rawText, [
		...(customWakePhrases ?? []),
		...BUILTIN_WAKE_PHRASES,
	]);

export const matchFocusPhrase = (
	rawText: string,
	customFocusPhrases?: string[],
): WakeMatchResult =>
	matchPrefixPhrase(rawText, [
		...(customFocusPhrases ?? []),
		...BUILTIN_FOCUS_PHRASES,
	]);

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

const PLAIN_COMMANDS: Array<[Set<string>, VoiceCommand['kind']]> = [
	[
		new Set([
			'новая строка',
			'перенос строки',
			'с новой строки',
			'new line',
			'newline',
		]),
		'insert-newline',
	],
	[new Set(['новый абзац', 'new paragraph']), 'insert-paragraph'],
	[
		new Set([
			'в начало текста',
			'курсор в начало',
			'go to the start',
			'cursor to start',
			'to the beginning',
		]),
		'cursor-start',
	],
	[
		new Set([
			'в конец текста',
			'курсор в конец',
			'go to the end',
			'cursor to end',
		]),
		'cursor-end',
	],
];

const stripPolite = (s: string): string =>
	s.replace(/^(?:пожалуйста|please)\s+|\s+(?:пожалуйста|плиз|please)$/giu, '');

const CODE_ORDINALS = new Map<string, 'first' | 'last' | number>([
	['первый', 'first'],
	['первого', 'first'],
	['один', 'first'],
	['first', 'first'],
	['one', 'first'],
	['последний', 'last'],
	['последнего', 'last'],
	['last', 'last'],
	['второй', 2],
	['второго', 2],
	['два', 2],
	['две', 2],
	['two', 2],
	['третий', 3],
	['третьего', 3],
	['три', 3],
	['three', 3],
]);

const codeWhich = (token: string): 'first' | 'last' | number | null => {
	const key = canonical(token);
	const known = CODE_ORDINALS.get(key);
	if (known !== undefined) return known;
	if (/^\d+$/.test(key)) {
		const n = Number(key);
		return n === 1 ? 'first' : n;
	}
	return null;
};

const COPY_CODE_PATTERNS: RegExp[] = [
	/^скопируй(?:\s+(\S+))?\s+(?:сниппет|блок кода|код)$/iu,
	/^скопируй\s+(?:сниппет|блок кода|код)\s+(?:номер\s+)?(\S+)$/iu,
	/^copy(?:\s+the)?(?:\s+(\S+))?\s+(?:snippet|code block|code)$/iu,
	/^copy(?:\s+the)?\s+(?:snippet|code block|code)\s+(?:number\s+)?(\S+)$/iu,
];

const NUMBERS_SHOW = new Set([
	'номера',
	'покажи номера',
	'включи номера',
	'режим номеров',
	'numbers',
	'show numbers',
	'number mode',
]);
const NUMBERS_HIDE = new Set([
	'убери номера',
	'скрой номера',
	'выключи номера',
	'hide numbers',
	'numbers off',
]);

const NUMBER_WORDS = new Map<string, number>([
	['один', 1],
	['одна', 1],
	['два', 2],
	['две', 2],
	['три', 3],
	['четыре', 4],
	['пять', 5],
	['шесть', 6],
	['семь', 7],
	['восемь', 8],
	['девять', 9],
	['десять', 10],
	['одиннадцать', 11],
	['двенадцать', 12],
	['тринадцать', 13],
	['четырнадцать', 14],
	['пятнадцать', 15],
	['one', 1],
	['two', 2],
	['three', 3],
	['four', 4],
	['five', 5],
	['six', 6],
	['seven', 7],
	['eight', 8],
	['nine', 9],
	['ten', 10],
]);

const NUMBER_COMMAND =
	/^(открой|нажми|реплай|ответь на|скопируй|open|click|reply|reply to|copy)\s+(?:номер\s+|number\s+)?(\S+)$/iu;

const numberCommand = (text: string): VoiceCommand | null => {
	const m = NUMBER_COMMAND.exec(text);
	if (!m) return null;
	const token = canonical(m[2]);
	const n = /^\d{1,3}$/.test(token) ? Number(token) : NUMBER_WORDS.get(token);
	if (!n || n < 1) return null;
	const verb = canonical(m[1]);
	if (['открой', 'нажми', 'open', 'click'].includes(verb)) {
		return { kind: 'number-open', n };
	}
	if (['реплай', 'ответь на', 'reply', 'reply to'].includes(verb)) {
		return { kind: 'number-reply', n };
	}
	return { kind: 'number-copy', n };
};

const OPEN_BROWSER_ANY = new Set([
	'браузере',
	'браузер',
	'browser',
	'the browser',
]);

const hasAlias = (table: object, key: string): boolean =>
	Object.prototype.hasOwnProperty.call(table, key);

const browserApp = (
	word: string | undefined,
): { app: OpenBrowserId | null } | null => {
	if (word === undefined) return { app: null };
	const key = canonical(word);
	if (OPEN_BROWSER_ANY.has(key)) return { app: null };
	return hasAlias(BROWSER_ALIASES, key) ? { app: BROWSER_ALIASES[key] } : null;
};

const appTarget = (word: string): 'finder' | OpenEditorId | null => {
	const key = canonical(word);
	return hasAlias(EDITOR_ALIASES, key) ? EDITOR_ALIASES[key] : null;
};

const thisTarget = (word: string): VoiceCommand => {
	const browser = browserApp(word);
	if (browser) {
		return {
			kind: 'open-link',
			app: browser.app,
			which: 'last',
			scope: 'this',
		};
	}
	const app = appTarget(word);
	if (app) return { kind: 'open-path', app, scope: 'this' };
	return {
		kind: 'open-path',
		app: null,
		scope: 'this',
		unknownApp: word.trim(),
	};
};

const matchOpenInApp = (text: string): VoiceCommand | null => {
	const link =
		/^открой\s+(?:(?:пожалуйста|плиз)\s+)?(последнюю|предыдущую)\s+ссылку(?:\s+в\s+(.+))?$/iu.exec(
			text,
		) ??
		/^open\s+(?:please\s+)?(?:the\s+)?(last|previous)\s+link(?:\s+in\s+(.+))?$/iu.exec(
			text,
		);
	if (link) {
		const which = /^(последнюю|last)$/iu.test(link[1]) ? 'last' : 'previous';
		const browser = browserApp(link[2]);
		if (!browser) {
			return {
				kind: 'open-link',
				app: null,
				which,
				unknownApp: link[2].trim(),
			};
		}
		return { kind: 'open-link', app: browser.app, which };
	}

	const self =
		/^открой\s+(?:(?:пожалуйста|плиз)\s+)?это\s+в\s+(.+)$/iu.exec(text) ??
		/^open\s+(?:please\s+)?this\s+in\s+(.+)$/iu.exec(text);
	if (self) return thisTarget(self[1]);

	const path =
		/^(?:покажи|открой)\s+(?:(?:пожалуйста|плиз)\s+)?(последний\s+файл|папку)\s+в\s+(.+)$/iu.exec(
			text,
		) ??
		/^(?:show|open)\s+(?:please\s+)?(?:the\s+)?(last\s+file|folder)\s+in\s+(.+)$/iu.exec(
			text,
		);
	if (path) {
		const scope = /^(папку|folder)$/iu.test(path[1]) ? 'folder' : 'file';
		const app = appTarget(path[2]);
		if (!app) {
			return {
				kind: 'open-path',
				app: null,
				scope,
				unknownApp: path[2].trim(),
			};
		}
		return { kind: 'open-path', app, scope };
	}

	return null;
};

const matchExtendedCommand = (
	text: string,
	techNormalize: boolean | undefined,
	numbersActive: boolean | undefined,
): VoiceCommand | null => {
	const plain = canonical(text);
	for (const [phrases, kind] of PLAIN_COMMANDS) {
		if (phrases.has(plain)) return { kind } as VoiceCommand;
	}
	if (NUMBERS_SHOW.has(plain)) return { kind: 'numbers-show' };
	if (NUMBERS_HIDE.has(plain)) return { kind: 'numbers-hide' };
	if (numbersActive) {
		const numbered = numberCommand(text);
		if (numbered) return numbered;
	}

	const openInApp = matchOpenInApp(text);
	if (openInApp) return openInApp;

	const afterWord =
		/^(?:после слова|after the word)\s+(?:"([^"]+)"|«([^»]+)»|(\S+))\s+(?:вставь|добавь|insert)\s+(.+)$/iu.exec(
			text,
		);
	if (afterWord) {
		const word = (afterWord[1] ?? afterWord[2] ?? afterWord[3]).trim();
		const body = afterWord[4].trim();
		if (word && body) {
			return {
				kind: 'insert-after-word',
				word,
				text: techNormalize ? normalizeTechTerms(body) : body,
			};
		}
	}

	const replyMatch =
		/^(?:сделай\s+реплай|реплай|ответь)\s+на\s+сообщение\s+(?:про|со\s+словами)\s+(.+)$/iu.exec(
			text,
		) ?? /^reply\s+to\s+(?:the\s+)?message\s+about\s+(.+)$/iu.exec(text);
	if (replyMatch) {
		const query = replyMatch[1].trim();
		if (query) return { kind: 'reply-to-fragment', query };
	}

	const copyMessage =
		/^скопируй\s+(последнее|предыдущее|предпоследнее)\s+сообщение(?:\s+(как обычный текст|как простой текст|без форматирования))?$/iu.exec(
			text,
		);
	if (copyMessage) {
		return {
			kind: 'copy-message',
			which: copyMessage[1].toLowerCase() === 'последнее' ? 'last' : 'previous',
			plain: copyMessage[2] !== undefined,
		};
	}
	const copyMessageEn =
		/^copy\s+(?:the\s+)?(last|previous)\s+message(\s+as\s+plain\s+text)?$/iu.exec(
			text,
		);
	if (copyMessageEn) {
		return {
			kind: 'copy-message',
			which: copyMessageEn[1].toLowerCase() === 'last' ? 'last' : 'previous',
			plain: copyMessageEn[2] !== undefined,
		};
	}

	for (const re of COPY_CODE_PATTERNS) {
		const m = re.exec(text);
		if (!m) continue;
		const which = m[1] === undefined ? 'last' : codeWhich(m[1]);
		if (which !== null) return { kind: 'copy-code', which };
	}

	return null;
};

const REPLACE_PATTERNS: RegExp[] = [
	/^(?:замени|поправь|исправь)\s+(.+?)\s+на\s+(.+)$/iu,
	/^replace\s+(.+?)\s+with\s+(.+)$/iu,
];

const OPEN_ARTIFACTS_RE =
	/^(?:открой|покажи|open|show)(?:\s+(?:мне|me))?(?:\s+(?:вкладку|the|tab))?\s+(?:артефакты?|artifacts?)(?:\s+(?:пожалуйста|please))?$/;

const SWITCH_PATTERNS: RegExp[] = [
	/^(?:открой|покажи|переключи\s+на|переключись\s+на|переключи|перейди\s+к|перейди\s+в|перейди\s+на|перейди|зайди\s+в|зайди\s+на|давай\s+в|к\s+чату)\s+(?:(?:пожалуйста|плиз)\s+)?(?:(?:чат|чату|комнату|сессию)\s+)?(?:(?:с|в|на|к)\s+)?(.+)$/iu,
	/^(?:open|switch\s+to|switch|go\s+to)\s+(?:please\s+)?(?:(?:chat|room|session)\s+)?(?:(?:with|on|in)\s+)?(.+)$/iu,
];

const BUILTIN_TRAILING_SEND = ['отправь', 'отправить', 'send'];

const escapeRegExp = (s: string): string =>
	s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const matchTrailingSend = (
	rawText: string,
	customSendPhrases?: string[],
): string | null => {
	const triggers = [
		...(customSendPhrases ?? []).map((p) => canonical(p)).filter(Boolean),
		...BUILTIN_TRAILING_SEND,
	];
	const unique = [...new Set(triggers)].sort((a, b) => b.length - a.length);
	const folded = rawText.replace(/ё/giu, (ch) => (ch === 'Ё' ? 'Е' : 'е'));
	for (const trigger of unique) {
		const pattern = new RegExp(
			`[.,!?\\s]+${escapeRegExp(trigger)}[.!?\\s]*$`,
			'iu',
		);
		const m = pattern.exec(folded);
		if (!m) continue;
		const body = rawText
			.slice(0, m.index)
			.replace(/[.,!?\s]+$/u, '')
			.trim();
		if (HAS_ALNUM_RE.test(body)) {
			return body;
		}
	}
	return null;
};

const SCROLL_VERB_RU =
	'(?:прокрути|прокручивай|пролистай|промотай|листай|мотай|скролл|скролль|скрольни|крути)';
const SCROLL_DIR_UP_RU = '(?:вверх|наверх)';
const SCROLL_DIR_DOWN_RU = '(?:вниз)';
const scrollTargetRes = (target: string): Array<[RegExp, 'up' | 'down']> => {
	const ru = (dir: string) => [
		new RegExp(
			`^(?:${SCROLL_VERB_RU} )?(?:на )?(?:одну |одно |1 )?${target} ${dir}$`,
			'u',
		),
		new RegExp(
			`^(?:${SCROLL_VERB_RU} )?${dir} (?:на )?(?:одну |одно |1 )?${target}$`,
			'u',
		),
	];
	return [
		...ru(SCROLL_DIR_UP_RU).map((re): [RegExp, 'up'] => [re, 'up']),
		...ru(SCROLL_DIR_DOWN_RU).map((re): [RegExp, 'down'] => [re, 'down']),
	];
};
const MESSAGE_SCROLL_RES = [
	...scrollTargetRes('сообщени[ея]'),
	[/^(?:scroll )?(up|down)(?: by)?(?: one)? message$/u, 'en'],
] as Array<[RegExp, 'up' | 'down' | 'en']>;
const PAGE_SCROLL_RES = [
	...scrollTargetRes('страниц[ауе]'),
	[/^(?:scroll )?(up|down)(?: by)?(?: one)? page$/u, 'en'],
] as Array<[RegExp, 'up' | 'down' | 'en']>;

const matchScrollTarget = (
	norm: string,
	res: Array<[RegExp, 'up' | 'down' | 'en']>,
): 'up' | 'down' | null => {
	for (const [re, dir] of res) {
		const m = re.exec(norm);
		if (m) return dir === 'en' ? (m[1] as 'up' | 'down') : dir;
	}
	return null;
};

const SCROLL_FILLER_RE = /\s+(?:пожалуйста|please)$/u;

const matchScrollPhrase = (rawNorm: string): VoiceCommand | null => {
	const norm = rawNorm
		.replace(/[,.;:!?]/gu, ' ')
		.replace(/\s+/g, ' ')
		.trim()
		.replace(SCROLL_FILLER_RE, '');
	const verbDir = new RegExp(
		`^${SCROLL_VERB_RU} (${SCROLL_DIR_UP_RU}|${SCROLL_DIR_DOWN_RU})$`,
		'u',
	).exec(norm);
	if (verbDir) {
		return {
			kind:
				verbDir[1] === 'вниз' ? 'scroll-next-message' : 'scroll-prev-message',
		};
	}
	const msg = matchScrollTarget(norm, MESSAGE_SCROLL_RES);
	if (msg) {
		return {
			kind: msg === 'up' ? 'scroll-prev-message' : 'scroll-next-message',
		};
	}
	const page = matchScrollTarget(norm, PAGE_SCROLL_RES);
	if (page) return { kind: page === 'up' ? 'scroll-up' : 'scroll-down' };
	return null;
};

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

	if (options.pendingAction && (norm === 'стоп' || norm === 'stop')) {
		return { kind: 'cancel' };
	}

	if (options.autoScrollActive && (norm === 'стоп' || norm === 'stop')) {
		return { kind: 'auto-scroll-stop' };
	}

	if (WALK_START_PHRASES.has(norm)) return { kind: 'walk-start' };

	if (options.customSleepPhrases?.length) {
		for (const phrase of options.customSleepPhrases) {
			if (canonical(phrase) === norm) {
				return { kind: 'sleep' };
			}
		}
	}

	if (options.customSendPhrases?.length) {
		for (const phrase of options.customSendPhrases) {
			if (canonical(phrase) === norm) {
				return { kind: 'send' };
			}
		}
	}

	for (const [phrases, kind] of EXACT_COMMANDS) {
		if (phrases.has(norm)) {
			return { kind } as VoiceCommand;
		}
	}

	const scrollCmd = matchScrollPhrase(norm);
	if (scrollCmd) return scrollCmd;

	const cleaned = stripEdgePunctuation(trimmed);
	const extended = matchExtendedCommand(
		stripPolite(cleaned),
		options.techNormalize,
		options.numbersActive,
	);
	if (extended) return extended;
	const promise = parsePromiseUtterance(cleaned, options.now ?? new Date());
	if (promise) {
		return {
			kind: 'promise-routine',
			original: cleaned,
			title: promise.title,
			date: promise.date,
			time: promise.time,
		};
	}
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

	if (OPEN_ARTIFACTS_RE.test(norm)) return { kind: 'open-artifacts' };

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
		if (/артефакт|artifact/i.test(roomQuery)) continue;
		return {
			kind: 'room-not-found',
			query: roomQuery,
			ambiguous: matched.ambiguous,
		};
	}

	const trailingBody = matchTrailingSend(trimmed, options.customSendPhrases);
	if (trailingBody !== null) {
		const text = options.techNormalize
			? normalizeTechTerms(trailingBody)
			: trailingBody;
		return { kind: 'dictate-and-send', text };
	}

	const text = options.techNormalize ? normalizeTechTerms(trimmed) : trimmed;
	return { kind: 'dictate', text };
};
