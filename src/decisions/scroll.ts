export interface ScrollEntry {
	seq: number | null;
	offset: number;
	atBottom: boolean;
	last: number;
	ts: number;
}
export type ScrollMemory = Record<string, ScrollEntry>;

export const SCROLL_KEY = 'decisions.chatScroll.v1';
export const SCROLL_CAP = 200;
export const BOTTOM_THRESHOLD = 48;

const isEntry = (value: unknown): value is ScrollEntry => {
	if (!value || typeof value !== 'object') return false;
	const v = value as Record<string, unknown>;
	return (
		(v.seq === null || typeof v.seq === 'number') &&
		typeof v.offset === 'number' &&
		typeof v.atBottom === 'boolean' &&
		typeof v.last === 'number' &&
		typeof v.ts === 'number'
	);
};

export const loadScroll = (storage: Pick<Storage, 'getItem'>): ScrollMemory => {
	try {
		const parsed: unknown = JSON.parse(storage.getItem(SCROLL_KEY) ?? '{}');
		if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
			return {};
		}
		const result: ScrollMemory = {};
		for (const [id, entry] of Object.entries(parsed)) {
			if (isEntry(entry)) result[id] = entry;
		}
		return result;
	} catch {
		return {};
	}
};

export const saveScroll = (
	storage: Pick<Storage, 'setItem'>,
	memory: ScrollMemory,
): void => {
	try {
		storage.setItem(SCROLL_KEY, JSON.stringify(memory));
	} catch {
		return;
	}
};

export const setScroll = (
	memory: ScrollMemory,
	id: string,
	entry: ScrollEntry,
	cap: number = SCROLL_CAP,
): ScrollMemory => {
	const next: ScrollMemory = { ...memory, [id]: entry };
	const ids = Object.keys(next);
	if (ids.length <= cap) return next;
	ids
		.filter((key) => key !== id)
		.sort((a, b) => next[a].ts - next[b].ts)
		.slice(0, ids.length - cap)
		.forEach((key) => delete next[key]);
	return next;
};

export const pruneScroll = (
	memory: ScrollMemory,
	openIds: ReadonlySet<string>,
): ScrollMemory => {
	const keep = Object.keys(memory).filter((id) => openIds.has(id));
	if (keep.length === Object.keys(memory).length) return memory;
	const next: ScrollMemory = {};
	for (const id of keep) next[id] = memory[id];
	return next;
};

export const loadStoredScroll = (): ScrollMemory => {
	try {
		return loadScroll(window.localStorage);
	} catch {
		return {};
	}
};

export const rememberScroll = (id: string, entry: ScrollEntry): void => {
	try {
		saveScroll(
			window.localStorage,
			setScroll(loadScroll(window.localStorage), id, entry),
		);
	} catch {
		return;
	}
};

export const pruneStoredScroll = (openIds: ReadonlySet<string>): void => {
	try {
		const memory = loadScroll(window.localStorage);
		const next = pruneScroll(memory, openIds);
		if (next !== memory) saveScroll(window.localStorage, next);
	} catch {
		return;
	}
};

export const isAtBottom = (
	scrollTop: number,
	clientHeight: number,
	scrollHeight: number,
	threshold: number = BOTTOM_THRESHOLD,
): boolean => scrollHeight - scrollTop - clientHeight <= threshold;

export const maxSeq = (messages: ReadonlyArray<{ seq: number }>): number =>
	messages.reduce((max, m) => (m.seq > max ? m.seq : max), 0);

export const unreadCount = (
	messages: ReadonlyArray<{ seq: number }>,
	lastSeenSeq: number,
): number => messages.filter((m) => m.seq > lastSeenSeq).length;

export type RestoreTarget =
	{ kind: 'bottom' } | { kind: 'anchor'; seq: number; offset: number };

export const restoreTarget = (
	entry: ScrollEntry | undefined,
	seqs: ReadonlyArray<number>,
): RestoreTarget => {
	if (!entry || entry.atBottom || entry.seq === null) return { kind: 'bottom' };
	const anchor = entry.seq;
	const exact = seqs.includes(anchor);
	const next = exact ? anchor : Math.min(...seqs.filter((s) => s > anchor));
	if (!Number.isFinite(next)) return { kind: 'bottom' };
	return { kind: 'anchor', seq: next, offset: exact ? entry.offset : 0 };
};
