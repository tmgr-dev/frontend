export interface PromiseRoutine {
	title: string;
	date: string;
	time: string;
	dueAtIso: string;
}

interface Token {
	raw: string;
	key: string;
}

interface Amount {
	value: number;
	length: number;
}

interface Clock {
	hour: number;
	minute: number;
	length: number;
}

interface Match {
	length: number;
	at: (now: Date) => Date;
}

const EDGE_PUNCTUATION = /^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu;
const RU_OPENERS = new Set(['обещал', 'обещала', 'пообещал', 'пообещала']);
const RELATIVE_LEADS = new Set(['через', 'in']);
const ARTICLES = new Set(['a', 'an']);
const CLOCK_PREFIXES = new Set(['в', 'at']);
const HOUR_WORDS = new Set(['час', 'часа', 'часов']);
const DAY_WORDS = new Set(['завтра', 'сегодня', 'tomorrow', 'today']);
const MERIDIEMS = new Set(['am', 'pm']);

const NUMBER_WORDS = new Map<string, number>([
	['один', 1],
	['одна', 1],
	['одну', 1],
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
	['шестнадцать', 16],
	['семнадцать', 17],
	['восемнадцать', 18],
	['девятнадцать', 19],
	['двадцать', 20],
	['тридцать', 30],
	['сорок', 40],
	['пятьдесят', 50],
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
	['eleven', 11],
	['twelve', 12],
	['thirteen', 13],
	['fourteen', 14],
	['fifteen', 15],
	['sixteen', 16],
	['seventeen', 17],
	['eighteen', 18],
	['nineteen', 19],
	['twenty', 20],
	['thirty', 30],
	['forty', 40],
	['fifty', 50],
]);

const UNIT_MINUTES = new Map<string, number>([
	['час', 60],
	['часа', 60],
	['часов', 60],
	['hour', 60],
	['hours', 60],
	['минуту', 1],
	['минута', 1],
	['минуты', 1],
	['минут', 1],
	['minute', 1],
	['minutes', 1],
]);

const RELATIVE_PHRASES: Array<{ words: string[]; minutes: number }> = [
	{ words: ['полчаса'], minutes: 30 },
	{ words: ['полтора', 'часа'], minutes: 90 },
	{ words: ['half', 'an', 'hour'], minutes: 30 },
];

const DAY_OFFSETS = new Map<string, number>([
	['сегодня', 0],
	['today', 0],
	['завтра', 1],
	['tomorrow', 1],
]);

const DAYPARTS = new Map<string, { hour: number; minute: number }>([
	['утром', { hour: 9, minute: 0 }],
	['morning', { hour: 9, minute: 0 }],
	['вечером', { hour: 19, minute: 0 }],
	['evening', { hour: 19, minute: 0 }],
]);

const tokenize = (text: string): Token[] =>
	text
		.split(/\s+/)
		.map((raw) => raw.replace(EDGE_PUNCTUATION, ''))
		.filter((raw) => raw.length > 0)
		.map((raw) => ({ raw, key: raw.toLowerCase().replace(/ё/g, 'е') }));

const isCapitalised = (raw: string) =>
	raw.charAt(0) !== raw.charAt(0).toLowerCase();

const capitalise = (text: string) =>
	text.charAt(0).toUpperCase() + text.slice(1);

const pad = (value: number, width = 2) => String(value).padStart(width, '0');

const ceilToMinute = (date: Date) => {
	const next = new Date(date);
	if (next.getSeconds() > 0 || next.getMilliseconds() > 0) {
		next.setMinutes(next.getMinutes() + 1);
	}
	next.setSeconds(0, 0);
	return next;
};

const readAmount = (tokens: Token[], j: number): Amount | null => {
	const key = tokens[j]?.key ?? '';
	if (/^\d{1,2}$/.test(key)) return { value: Number(key), length: 1 };
	const value = NUMBER_WORDS.get(key);
	if (value === undefined) return null;
	const unit = NUMBER_WORDS.get(tokens[j + 1]?.key ?? '');
	if (value >= 20 && value % 10 === 0 && unit !== undefined && unit < 10) {
		return { value: value + unit, length: 2 };
	}
	return { value, length: 1 };
};

const readQuantity = (tokens: Token[], j: number): Amount | null => {
	const key = tokens[j]?.key;
	if (key === undefined) return null;
	if (ARTICLES.has(key)) return { value: 1, length: 1 };
	return readAmount(tokens, j) ?? { value: 1, length: 0 };
};

const offsetMatch = (length: number, minutes: number): Match => ({
	length,
	at: (now) => ceilToMinute(new Date(now.getTime() + minutes * 60000)),
});

const relative = (tokens: Token[], i: number): Match | null => {
	if (!RELATIVE_LEADS.has(tokens[i]?.key ?? '')) return null;
	const phrase = RELATIVE_PHRASES.find(({ words }) =>
		words.every((word, k) => tokens[i + 1 + k]?.key === word),
	);
	if (phrase) return offsetMatch(phrase.words.length + 1, phrase.minutes);
	const quantity = readQuantity(tokens, i + 1);
	if (!quantity) return null;
	const unitMinutes = UNIT_MINUTES.get(
		tokens[i + 1 + quantity.length]?.key ?? '',
	);
	if (unitMinutes === undefined) return null;
	return offsetMatch(quantity.length + 2, quantity.value * unitMinutes);
};

const readClock = (tokens: Token[], j: number): Clock | null => {
	if (!CLOCK_PREFIXES.has(tokens[j]?.key ?? '')) return null;
	const k = j + 1;
	const first = tokens[k];
	if (!first) return null;

	let hour: number;
	let minute = 0;
	let end: number;
	let meridiem: string | undefined;

	const hm = /^(\d{1,2}):(\d{2})$/.exec(first.key);
	const withMeridiem = /^(\d{1,2})(am|pm)$/.exec(first.key);
	if (hm) {
		hour = Number(hm[1]);
		minute = Number(hm[2]);
		end = k + 1;
	} else if (withMeridiem) {
		hour = Number(withMeridiem[1]);
		meridiem = withMeridiem[2];
		end = k + 1;
	} else {
		const amount = readAmount(tokens, k);
		if (!amount) return null;
		hour = amount.value;
		end = k + amount.length;
		const hasHourWord = HOUR_WORDS.has(tokens[end]?.key ?? '');
		if (hasHourWord) end += 1;
		const isDigits = /^\d{1,2}$/.test(first.key);
		const dayBefore = DAY_WORDS.has(tokens[j - 1]?.key ?? '');
		const meridiemAfter = MERIDIEMS.has(tokens[end]?.key ?? '');
		if (
			!hasHourWord &&
			!meridiemAfter &&
			!dayBefore &&
			!(isDigits && hour >= 13)
		) {
			return null;
		}
	}

	if (meridiem === undefined && MERIDIEMS.has(tokens[end]?.key ?? '')) {
		meridiem = tokens[end].key;
		end += 1;
	}
	if (meridiem !== undefined) {
		if (hour < 1 || hour > 12) return null;
		if (meridiem === 'pm' && hour < 12) hour += 12;
		if (meridiem === 'am' && hour === 12) hour = 0;
	}
	if (hour > 23 || minute > 59) return null;
	return { hour, minute, length: end - j };
};

const readDaypart = (tokens: Token[], j: number): Clock | null => {
	if (tokens[j]?.key === 'после' && tokens[j + 1]?.key === 'обеда') {
		return { hour: 14, minute: 0, length: 2 };
	}
	const part = DAYPARTS.get(tokens[j]?.key ?? '');
	return part ? { ...part, length: 1 } : null;
};

const resolveClock = (
	now: Date,
	dayOffset: number | undefined,
	clock: Clock,
): Date => {
	const day = now.getDate() + (dayOffset ?? 0);
	const target = new Date(
		now.getFullYear(),
		now.getMonth(),
		day,
		clock.hour,
		clock.minute,
	);
	if (dayOffset === 1 || target > now) return target;
	return new Date(
		now.getFullYear(),
		now.getMonth(),
		day + 1,
		clock.hour,
		clock.minute,
	);
};

const absolute = (tokens: Token[], i: number): Match | null => {
	const dayOffset = DAY_OFFSETS.get(tokens[i]?.key ?? '');
	const start = dayOffset === undefined ? i : i + 1;
	const clock = readClock(tokens, start) ?? readDaypart(tokens, start);
	if (!clock) return null;
	return {
		length: start - i + clock.length,
		at: (now) => resolveClock(now, dayOffset, clock),
	};
};

const isDative = (key: string) => /(у|ю|е|ям|ам)$/.test(key);
const isInfinitive = (key: string) => /(ть|ти|чь)$/.test(key);

const ruTitle = (words: Token[]) => {
	let list = words;
	if (list.length >= 2 && isDative(list[0].key) && list[1].key === 'что') {
		list = [list[0], ...list.slice(2)];
	}
	if (list[0]?.key === 'что') list = list.slice(1);
	if (list.length === 1 && isDative(list[0].key)) return '';
	if (list.length >= 2 && isDative(list[0].key) && isInfinitive(list[1].key)) {
		list = [...list.slice(1), list[0]];
	}
	return capitalise(list.map((token) => token.raw).join(' '));
};

const enTitle = (before: Token[], after: Token[]) => {
	const first = before[0];
	const whom =
		first &&
		isCapitalised(first.raw) &&
		(before.length === 1 || before[1].key === 'to')
			? first
			: undefined;
	let what = [...(whom ? before.slice(1) : before), ...after];
	if (what[0]?.key === 'to') what = what.slice(1);
	const body = capitalise(what.map((token) => token.raw).join(' '));
	if (!body) return '';
	return whom ? `${body} - ${whom.raw}` : body;
};

const splitOpener = (tokens: Token[]) => {
	const ruStart = tokens[0]?.key === 'я' ? 1 : 0;
	if (RU_OPENERS.has(tokens[ruStart]?.key ?? '')) {
		return { lang: 'ru' as const, rest: tokens.slice(ruStart + 1) };
	}
	if (tokens[0]?.key === 'i' && tokens[1]?.key === 'promised') {
		return { lang: 'en' as const, rest: tokens.slice(2) };
	}
	return null;
};

const extractSchedule = (
	rest: Token[],
	lang: 'ru' | 'en',
	now: Date,
): PromiseRoutine | null => {
	let when: Match | null = null;
	let whenAt = -1;
	for (let i = 0; i < rest.length; i++) {
		when = relative(rest, i) ?? absolute(rest, i);
		if (when) {
			whenAt = i;
			break;
		}
	}
	if (!when) return null;

	const before = rest.slice(0, whenAt);
	const after = rest.slice(whenAt + when.length);
	const title =
		lang === 'ru' ? ruTitle([...before, ...after]) : enTitle(before, after);
	if (!title) return null;

	const due = when.at(now);
	const date = `${pad(due.getFullYear(), 4)}-${pad(due.getMonth() + 1)}-${pad(due.getDate())}`;
	const time = `${pad(due.getHours())}:${pad(due.getMinutes())}`;
	return { title, date, time, dueAtIso: `${date}T${time}:00` };
};

export const parsePromiseUtterance = (
	text: string,
	now: Date,
): PromiseRoutine | null => {
	const opener = splitOpener(tokenize(text));
	if (!opener) return null;
	return extractSchedule(opener.rest, opener.lang, now);
};

export const parseRoutineSchedule = (
	text: string,
	now: Date,
	langHint?: 'ru' | 'en',
): PromiseRoutine | null => {
	const tokens = tokenize(text);
	if (!tokens.length) return null;
	const lang = langHint ?? (/[а-яё]/i.test(text) ? 'ru' : 'en');
	return extractSchedule(tokens, lang, now);
};
