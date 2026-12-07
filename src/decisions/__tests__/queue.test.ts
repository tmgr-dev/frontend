import {
	WITHDRAWN_WINDOW_MS,
	buildQueue,
	filterCards,
	flattenQueue,
	groupKey,
	groupLabel,
	initialCardId,
	isPending,
	isWithdrawn,
	keepsDraft,
	nextCardId,
	queueProgress,
	selectionAfterFilter,
	stepCardId,
	visibleCards,
	withdrawnCards,
} from '../queue';
import { makeCard } from './fixtures';

describe('buildQueue', () => {
	it('groups by project directory and labels with its base name', () => {
		const a = makeCard({ id: 'a' });
		const b = makeCard({ id: 'b', created_ms: 2000 });
		const c = makeCard({
			id: 'c',
			source: { agent: 'codex', cwd: '/work/beta/' },
		});
		const groups = buildQueue([a, b, c]);
		expect(groups.map((g) => g.label)).toEqual(['alpha', 'beta']);
		expect(groups[0].cards.map((x) => x.id)).toEqual(['a', 'b']);
	});

	it('falls back to session, then agent', () => {
		const s = makeCard({
			source: { agent: 'codex', session: 's1', title: 'T' },
		});
		const g = makeCard({ source: { agent: 'codex' } });
		expect(groupKey(s)).toBe('session:codex:s1');
		expect(groupLabel(s)).toBe('T');
		expect(groupKey(g)).toBe('agent:codex');
		expect(groupLabel(g)).toBe('codex');
	});

	it('puts blocking cards first, deferred last, then oldest first', () => {
		const older = makeCard({ id: 'older', created_ms: 1 });
		const newer = makeCard({ id: 'newer', created_ms: 5 });
		const blocking = makeCard({
			id: 'blocking',
			created_ms: 9,
			blocking: true,
		});
		const deferred = makeCard({
			id: 'deferred',
			created_ms: 0,
			state: 'deferred',
			blocking: true,
		});
		const ids = flattenQueue(
			buildQueue([deferred, newer, older, blocking]),
		).map((c) => c.id);
		expect(ids).toEqual(['blocking', 'older', 'newer', 'deferred']);
	});

	it('orders groups by their most urgent pending card', () => {
		const calm = makeCard({ id: 'calm', created_ms: 1 });
		const urgent = makeCard({
			id: 'urgent',
			created_ms: 50,
			blocking: true,
			source: { agent: 'codex', cwd: '/work/beta' },
		});
		const groups = buildQueue([calm, urgent]);
		expect(groups.map((g) => g.label)).toEqual(['beta', 'alpha']);
	});

	it('sinks resolved cards below pending ones in a group and groups without pending last', () => {
		const done = makeCard({ id: 'done', state: 'answered', created_ms: 1 });
		const open = makeCard({ id: 'open', created_ms: 2 });
		const other = makeCard({
			id: 'other',
			state: 'answered',
			created_ms: 0,
			source: { agent: 'codex', cwd: '/work/beta' },
		});
		const groups = buildQueue([other, done, open]);
		expect(groups.map((g) => g.label)).toEqual(['alpha', 'beta']);
		expect(groups[0].cards.map((c) => c.id)).toEqual(['open', 'done']);
	});
});

describe('visibleCards and progress', () => {
	it('keeps pending cards and the ones resolved in this window', () => {
		const cards = [
			makeCard({ id: 'p' }),
			makeCard({ id: 'r', state: 'answered' }),
			makeCard({ id: 'old', state: 'closed' }),
		];
		expect(visibleCards(cards, new Set(['r'])).map((c) => c.id)).toEqual([
			'p',
			'r',
		]);
	});

	it('reports done, pending and percent', () => {
		const cards = [
			makeCard({ id: 'a' }),
			makeCard({ id: 'b', state: 'answered' }),
			makeCard({ id: 'c', state: 'dismissed' }),
			makeCard({ id: 'd', state: 'deferred' }),
		];
		expect(queueProgress(cards)).toEqual({
			done: 2,
			total: 4,
			pending: 2,
			percent: 50,
		});
		expect(queueProgress([]).percent).toBe(0);
	});
});

describe('nextCardId and stepCardId', () => {
	const order = [
		makeCard({ id: 'a' }),
		makeCard({ id: 'b', state: 'answered' }),
		makeCard({ id: 'c', state: 'deferred' }),
		makeCard({ id: 'd' }),
	];

	it('advances to the next open card after the current one, wrapping', () => {
		expect(nextCardId(order, 'a')).toBe('d');
		expect(nextCardId(order, 'd')).toBe('a');
	});

	it('prefers open cards over deferred ones and falls back to deferred', () => {
		expect(nextCardId(order, 'a')).toBe('d');
		const onlyDeferred = [
			makeCard({ id: 'a', state: 'answered' }),
			makeCard({ id: 'c', state: 'deferred' }),
		];
		expect(nextCardId(onlyDeferred, 'a')).toBe('c');
	});

	it('returns null when nothing else is pending', () => {
		expect(nextCardId([makeCard({ id: 'a' })], 'a')).toBeNull();
		expect(nextCardId([], null)).toBeNull();
	});

	it('starts from the top when the current card is gone', () => {
		expect(nextCardId(order, 'zzz')).toBe('a');
	});

	it('steps through all cards with wrap-around', () => {
		expect(stepCardId(order, 'd', 1)).toBe('a');
		expect(stepCardId(order, 'a', -1)).toBe('d');
		expect(stepCardId(order, null, 1)).toBe('a');
		expect(stepCardId([], 'a', 1)).toBeNull();
	});
});

describe('initialCardId', () => {
	it('prefers an open card, then a deferred one', () => {
		const deferred = makeCard({ id: 'd', state: 'deferred' });
		const open = makeCard({ id: 'o', created_ms: 9 });
		expect(initialCardId([deferred, open])).toBe('o');
		expect(initialCardId([deferred])).toBe('d');
	});
	it('selects nothing when every card is finished', () => {
		expect(
			initialCardId([makeCard({ id: 'a', state: 'answered' })]),
		).toBeNull();
		expect(initialCardId([])).toBeNull();
	});
});

describe('closable cards', () => {
	it('offers the cross on open and deferred cards only', () => {
		expect(isPending(makeCard({ state: 'open' }))).toBe(true);
		expect(isPending(makeCard({ state: 'deferred' }))).toBe(true);
		expect(isPending(makeCard({ state: 'answered' }))).toBe(false);
		expect(isPending(makeCard({ state: 'closed' }))).toBe(false);
		expect(isPending(makeCard({ state: 'dismissed' }))).toBe(false);
	});

	it('moves to the next card when the closed one was current', () => {
		const order = [makeCard({ id: 'a' }), makeCard({ id: 'b' })];
		expect(nextCardId(order, 'a')).toBe('b');
	});
});

describe('filterCards', () => {
	const cards = [
		makeCard({
			id: 'a',
			title: 'Deploy the Frontend',
			context: 'prod rollout',
		}),
		makeCard({ id: 'b', title: 'Pick a name', question: 'Which LIBRARY?' }),
		makeCard({
			id: 'c',
			title: 'Other',
			links: {
				task: 'https://tmgr.dev/tmgrdev/tasks/10599',
				items: [
					{ kind: 'pr', url: 'https://github.com/o/r/pull/1' },
					{ kind: 'task', url: 'https://x.test/1', label: 'TM-882' },
				],
			},
		}),
	];

	it('returns every card for an empty or blank query', () => {
		expect(filterCards(cards, '')).toEqual(cards);
		expect(filterCards(cards, '   ')).toEqual(cards);
	});

	it('matches title case-insensitively', () => {
		expect(filterCards(cards, 'frontend').map((c) => c.id)).toEqual(['a']);
	});

	it('matches description fields', () => {
		expect(filterCards(cards, 'rollout').map((c) => c.id)).toEqual(['a']);
		expect(filterCards(cards, 'library').map((c) => c.id)).toEqual(['b']);
	});

	it('matches the task key but not link urls', () => {
		expect(filterCards(cards, 'tm-882').map((c) => c.id)).toEqual(['c']);
		expect(filterCards(cards, '10599')).toEqual([]);
	});

	it('ignores non-task link urls', () => {
		expect(filterCards(cards, 'github')).toEqual([]);
	});

	it('returns nothing when nothing matches', () => {
		expect(filterCards(cards, 'zzz')).toEqual([]);
	});
});

describe('selectionAfterFilter', () => {
	const deferred = makeCard({ id: 'd', state: 'deferred' });
	const open = makeCard({ id: 'o' });
	const answered = makeCard({ id: 'x', state: 'answered' });

	it('selects the first match while a query is active', () => {
		expect(selectionAfterFilter([deferred, open], 'abc')).toBe('d');
		expect(selectionAfterFilter([answered], 'abc')).toBe('x');
	});

	it('returns null when nothing matches', () => {
		expect(selectionAfterFilter([], 'abc')).toBeNull();
	});

	it('falls back to the initial card without a query', () => {
		expect(selectionAfterFilter([deferred, open], '  ')).toBe('o');
	});
});

describe('priority ordering', () => {
	it('ranks urgent, high, medium, low before blocking and age', () => {
		const cards = [
			makeCard({ id: 'low', priority: 'low' }),
			makeCard({ id: 'med', priority: 'medium', blocking: true }),
			makeCard({ id: 'high', priority: 'high', created_ms: 9000 }),
			makeCard({ id: 'urgent', priority: 'urgent', created_ms: 9500 }),
		];
		expect(buildQueue(cards)[0].cards.map((c) => c.id)).toEqual([
			'urgent',
			'high',
			'med',
			'low',
		]);
	});

	it('treats a missing priority as medium', () => {
		const old = makeCard({ id: 'old' });
		delete (old as Partial<typeof old>).priority;
		const low = makeCard({ id: 'low', priority: 'low' });
		const high = makeCard({ id: 'high', priority: 'high', created_ms: 5000 });
		expect(buildQueue([low, old, high])[0].cards.map((c) => c.id)).toEqual([
			'high',
			'old',
			'low',
		]);
	});

	it('keeps deferred cards after every priority', () => {
		const deferred = makeCard({
			id: 'd',
			state: 'deferred',
			priority: 'urgent',
		});
		const low = makeCard({ id: 'low', priority: 'low' });
		expect(buildQueue([deferred, low])[0].cards.map((c) => c.id)).toEqual([
			'low',
			'd',
		]);
	});

	it('orders groups by their best card', () => {
		const calm = makeCard({ id: 'a', source: { agent: 'x', cwd: '/w/calm' } });
		const hot = makeCard({
			id: 'b',
			created_ms: 9000,
			priority: 'urgent',
			source: { agent: 'x', cwd: '/w/hot' },
		});
		expect(buildQueue([calm, hot]).map((g) => g.label)).toEqual([
			'hot',
			'calm',
		]);
	});
});

describe('withdrawn cards', () => {
	const now = 10 * WITHDRAWN_WINDOW_MS;
	const withdrawn = (id: string, ago: number) =>
		makeCard({
			id,
			state: 'closed',
			closed_reason: 'withdrawn',
			withdrawn: { reason: 'stale', at_ms: now - ago },
		});

	it('are not pending and never visible in the pending queue', () => {
		const card = withdrawn('w', 1000);
		expect(isWithdrawn(card)).toBe(true);
		expect(isPending(card)).toBe(false);
		expect(visibleCards([card], new Set())).toEqual([]);
		expect(queueProgress(visibleCards([card], new Set()))).toMatchObject({
			total: 0,
			pending: 0,
		});
	});

	it('are not shown twice after being deferred and resolved here', () => {
		const card = withdrawn('d', 1000);
		expect(visibleCards([card], new Set(['d']))).toEqual([]);
		const answered = makeCard({ id: 'a', state: 'answered' });
		expect(visibleCards([answered], new Set(['a']))).toEqual([answered]);
	});

	it('keep their drafts for 24 hours, other finished cards do not', () => {
		expect(keepsDraft(withdrawn('w', 1000), now)).toBe(true);
		expect(keepsDraft(withdrawn('o', WITHDRAWN_WINDOW_MS + 1), now)).toBe(
			false,
		);
		expect(keepsDraft(makeCard({ state: 'open' }), now)).toBe(true);
		expect(keepsDraft(makeCard({ state: 'deferred' }), now)).toBe(true);
		expect(keepsDraft(makeCard({ state: 'answered' }), now)).toBe(false);
		expect(keepsDraft(makeCard({ state: 'closed' }), now)).toBe(false);
	});

	it('lists only the last 24 hours, newest first, filtered by query', () => {
		const cards = [
			withdrawn('old', WITHDRAWN_WINDOW_MS + 1),
			withdrawn('a', 5000),
			withdrawn('b', 1000),
			makeCard({ id: 'open' }),
		];
		expect(withdrawnCards(cards, now, '').map((c) => c.id)).toEqual(['b', 'a']);
		expect(withdrawnCards(cards, now, 'zzz')).toEqual([]);
	});
});
