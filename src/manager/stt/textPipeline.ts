export interface DictionaryEntry {
	said: string;
	insert: string;
}

export interface DictationOptions {
	selfCorrection: boolean;
	smartFormat: boolean;
	dictionary: DictionaryEntry[];
}

const MAX_DICTIONARY_ENTRIES = 500;

const word = (source: string): string => `(?:${source})(?![\\p{L}\\p{N}])`;

const CORRECTION_MARKER = new RegExp(
	'(?<![\\p{L}\\p{N}])(?:' +
		[
			word('ой[\\s,]+нет'),
			word('нет[\\s,]+точнее'),
			`(?<=[,.…—–-]\\s*)${word('точнее')}`,
			'(?:нет|не)(?=[\\s,]+сделай(?![\\p{L}\\p{N}]))',
			`(?<=[,.…—–-]\\s*)${word('вернее')}`,
			word('scratch\\s+that'),
			`(?:(?<=[,.…—–-]\\s*)|(?=\\s*[,.…—–-]))${word('no\\s+wait')}`,
			word('sorry,?\\s+I\\s+mean'),
		].join('|') +
		')',
	'iu',
);

const SEPARATOR = '[\\s,.…\\-–—]';
const LEADING_SEPARATORS = new RegExp(`^${SEPARATOR}+`, 'u');
const TRAILING_SEPARATORS = new RegExp(`${SEPARATOR}+$`, 'u');
const LEADING_WORD = /^[\p{L}\p{N}]+/u;
const SENTENCE_END = /[.!?][^.!?]*$/;

const PREPOSITIONS = [
	'на',
	'в',
	'во',
	'к',
	'ко',
	'с',
	'со',
	'по',
	'для',
	'у',
	'из',
	'от',
	'до',
	'за',
	'о',
	'про',
	'to',
	'on',
	'in',
	'at',
	'for',
	'from',
	'into',
];
const LEADING_PREPOSITION = new RegExp(
	`^(?:${PREPOSITIONS.join('|')})(?![\\p{L}\\p{N}])`,
	'iu',
);

const lastWordIndex = (text: string, target: string): number => {
	const pattern = new RegExp(
		`(?<![\\p{L}\\p{N}])${target}(?![\\p{L}\\p{N}])`,
		'giu',
	);
	let found = -1;
	for (const match of text.matchAll(pattern)) {
		found = match.index ?? found;
	}
	return found;
};

const joinHead = (head: string, tail: string): string =>
	head ? `${head} ${tail}` : tail;

const capitalize = (text: string): string =>
	text.charAt(0).toUpperCase() + text.slice(1);

const correctOnce = (text: string): string => {
	const marker = CORRECTION_MARKER.exec(text);
	if (!marker) return text;
	const rawBefore = text.slice(0, marker.index);
	const after = text
		.slice(marker.index + marker[0].length)
		.replace(LEADING_SEPARATORS, '');
	const before = rawBefore.replace(TRAILING_SEPARATORS, '');
	if (!after) return before;
	if (!before) return after;

	const preposition = after.match(LEADING_PREPOSITION)?.[0];
	if (preposition) {
		const index = lastWordIndex(before, preposition);
		if (index >= 0) {
			return joinHead(before.slice(0, index).trimEnd(), after);
		}
	}

	const leadingWord = after.match(LEADING_WORD)?.[0];
	if (leadingWord) {
		const index = lastWordIndex(before, leadingWord);
		if (index >= 0) {
			return joinHead(before.slice(0, index).trimEnd(), after);
		}
	}

	const sentenceEnd = before.search(SENTENCE_END);
	if (sentenceEnd < 0) return after;
	const head = before.slice(0, sentenceEnd + 1);
	return joinHead(head, capitalize(after));
};

export const startsWithCorrectionMarker = (text: string): boolean => {
	const marker = CORRECTION_MARKER.exec(text);
	return marker !== null && text.slice(0, marker.index).trim() === '';
};

export const applySelfCorrection = (text: string): string => {
	let out = text;
	let corrected = false;
	while (CORRECTION_MARKER.test(out)) {
		out = correctOnce(out);
		corrected = true;
	}
	if (!corrected) return text;

	out = out
		.replace(/[ \t]{2,}/g, ' ')
		.replace(/,(\s*,)+/g, ',')
		.trim();
	const sourceFirst = text.trimStart().charAt(0);
	if (sourceFirst !== sourceFirst.toLowerCase()) {
		out = capitalize(out);
	}
	return out;
};

const RU_NUMBERS: Record<string, number> = {
	один: 1,
	два: 2,
	три: 3,
	четыре: 4,
	пять: 5,
	шесть: 6,
	семь: 7,
	восемь: 8,
	девять: 9,
	десять: 10,
};

const ORDINALS: Record<string, number> = {
	первое: 1,
	второе: 2,
	третье: 3,
	четвертое: 4,
	четвёртое: 4,
	пятое: 5,
	шестое: 6,
	седьмое: 7,
	восьмое: 8,
	девятое: 9,
	десятое: 10,
	first: 1,
	second: 2,
	third: 3,
	fourth: 4,
	fifth: 5,
};

const ORDINAL_MARKER = new RegExp(
	'(?<![\\p{L}\\p{N}])(?:пункт\\s+(' +
		Object.keys(RU_NUMBERS).join('|') +
		`)|(${Object.keys(ORDINALS).join('|')}))(?![\\p{L}\\p{N}])`,
	'giu',
);

const LIST_ITEM_LEADING = /^[\s,;.:]*(?:и(?![\p{L}\p{N}])[\s,;.:]*)?/iu;

const ordinalNumber = (match: RegExpMatchArray): number => {
	const ru = match[1]?.toLowerCase();
	if (ru) return RU_NUMBERS[ru] ?? 0;
	return ORDINALS[match[2].toLowerCase()] ?? 0;
};

export const formatSpokenLists = (text: string): string => {
	const markers = [...text.matchAll(ORDINAL_MARKER)];
	if (markers.length < 2) return text;
	const numbers = markers.map(ordinalNumber);
	if (numbers.some((number, i) => number !== i + 1)) return text;

	const starts = markers.map((match) => (match.index ?? 0) + match[0].length);
	const ends = markers.map((match) => match.index ?? 0);
	const intro = text.slice(0, ends[0]).replace(/[\s,;]+$/u, '');
	const items = starts.map((start, i) =>
		text
			.slice(start, ends[i + 1] ?? text.length)
			.replace(LIST_ITEM_LEADING, '')
			.replace(/[\s,;]+$/u, ''),
	);
	if (items.some((item) => !item)) return text;

	const list = items.map((item, i) => `${i + 1}. ${item}`).join('\n');
	return intro ? `${intro}\n${list}` : list;
};

const NEWLINE_PHRASE = new RegExp(
	'[\\s,.;:]*(?<![\\p{L}\\p{N}])(?:(новый\\s+абзац|new\\s+paragraph)|с\\s+новой\\s+строки|новая\\s+строка|перенос\\s+строки|new\\s+line|newline)(?![\\p{L}\\p{N}])[\\s,.;:]*',
	'giu',
);

export const expandSpokenNewlines = (text: string): string =>
	text.replace(NEWLINE_PHRASE, (_match, paragraph?: string) =>
		paragraph ? '\n\n' : '\n',
	);

const DICTIONARY_SEPARATOR = /=>|->|→|\t/;

export const parseDictionary = (raw: string): DictionaryEntry[] => {
	const entries: DictionaryEntry[] = [];
	for (const line of raw.split(/\r?\n/)) {
		if (entries.length >= MAX_DICTIONARY_ENTRIES) break;
		const trimmed = line.trim();
		if (!trimmed || trimmed.startsWith('#')) continue;
		const separator = DICTIONARY_SEPARATOR.exec(trimmed);
		if (!separator) continue;
		const said = trimmed.slice(0, separator.index).trim();
		if (!said) continue;
		const insert = trimmed
			.slice(separator.index + separator[0].length)
			.trim()
			.replace(/\\n/g, '\n');
		entries.push({ said, insert });
	}
	return entries;
};

const escapeRegExp = (source: string): string =>
	source.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export const applyDictionary = (
	text: string,
	entries: DictionaryEntry[],
): string => {
	const replacements = new Map<string, string>();
	for (const { said, insert } of entries) {
		const key = said.trim().toLowerCase();
		if (key && !replacements.has(key)) replacements.set(key, insert);
	}
	if (replacements.size === 0) return text;

	const keys = [...replacements.keys()].sort((a, b) => b.length - a.length);
	const pattern = new RegExp(
		`(?<![\\p{L}\\p{N}])(?:${keys
			.map(escapeRegExp)
			.join('|')})(?![\\p{L}\\p{N}])`,
		'giu',
	);
	return text.replace(
		pattern,
		(match) => replacements.get(match.toLowerCase()) ?? match,
	);
};

export const postProcessDictation = (
	text: string,
	opts: DictationOptions,
): string => {
	let out = text;
	if (opts.selfCorrection) out = applySelfCorrection(out);
	if (opts.smartFormat) {
		out = formatSpokenLists(out);
		out = expandSpokenNewlines(out);
	}
	return applyDictionary(out, opts.dictionary).trim();
};
