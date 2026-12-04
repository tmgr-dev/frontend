import {
	SCROLL_KEY,
	isAtBottom,
	loadScroll,
	maxSeq,
	pruneScroll,
	restoreTarget,
	saveScroll,
	setScroll,
	unreadCount,
	type ScrollEntry,
} from '../scroll';

const memory = () => {
	const data = new Map<string, string>();
	return {
		getItem: (k: string) => data.get(k) ?? null,
		setItem: (k: string, v: string) => void data.set(k, v),
	};
};

const entry = (over: Partial<ScrollEntry> = {}): ScrollEntry => ({
	seq: 3,
	offset: 10,
	atBottom: false,
	last: 5,
	ts: 1,
	...over,
});

describe('scroll memory', () => {
	it('round-trips through storage and drops malformed entries', () => {
		const storage = memory();
		saveScroll(storage, { a: entry() });
		expect(loadScroll(storage)).toEqual({ a: entry() });
		storage.setItem(
			SCROLL_KEY,
			JSON.stringify({ a: entry(), b: { seq: 'x' }, c: 4 }),
		);
		expect(Object.keys(loadScroll(storage))).toEqual(['a']);
		storage.setItem(SCROLL_KEY, 'not json');
		expect(loadScroll(storage)).toEqual({});
	});

	it('caps entries by dropping the oldest', () => {
		let mem = {};
		for (let i = 0; i < 5; i++) {
			mem = setScroll(mem, `c${i}`, entry({ ts: i }), 3);
		}
		expect(Object.keys(mem).sort()).toEqual(['c2', 'c3', 'c4']);
	});

	it('prunes cards that are no longer open', () => {
		const mem = { a: entry(), b: entry() };
		expect(pruneScroll(mem, new Set(['a']))).toEqual({ a: entry() });
		expect(pruneScroll(mem, new Set(['a', 'b']))).toBe(mem);
	});
});

describe('stick and unread', () => {
	it('is at bottom within the threshold only', () => {
		expect(isAtBottom(552, 400, 1000)).toBe(true);
		expect(isAtBottom(551, 400, 1000)).toBe(false);
		expect(isAtBottom(0, 400, 300)).toBe(true);
	});

	it('counts unread by seq, not by list length', () => {
		const messages = [{ seq: 2 }, { seq: 4 }, { seq: 7 }];
		expect(unreadCount(messages, 4)).toBe(1);
		expect(unreadCount(messages, 0)).toBe(3);
		expect(unreadCount(messages, 7)).toBe(0);
		expect(maxSeq(messages)).toBe(7);
		expect(maxSeq([])).toBe(0);
	});
});

describe('restoreTarget', () => {
	it('goes to the bottom without memory or when it was at the bottom', () => {
		expect(restoreTarget(undefined, [1, 2])).toEqual({ kind: 'bottom' });
		expect(restoreTarget(entry({ atBottom: true }), [1, 3])).toEqual({
			kind: 'bottom',
		});
	});

	it('restores the anchor with its offset when it still exists', () => {
		expect(restoreTarget(entry(), [1, 3, 4])).toEqual({
			kind: 'anchor',
			seq: 3,
			offset: 10,
		});
	});

	it('falls back to the next message, then to the bottom', () => {
		expect(restoreTarget(entry(), [1, 4, 6])).toEqual({
			kind: 'anchor',
			seq: 4,
			offset: 0,
		});
		expect(restoreTarget(entry(), [1, 2])).toEqual({ kind: 'bottom' });
		expect(restoreTarget(entry(), [])).toEqual({ kind: 'bottom' });
	});
});
