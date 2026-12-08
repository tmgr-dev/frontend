import {
	applyFilter,
	buildQueue,
	emptyFilter,
	filterActive,
	filterOptions,
	flattenQueue,
	selectionAfterFilter,
} from '../queue';
import { makeCard } from './fixtures';

const ids = (cards: { id: string }[]): string[] => cards.map((c) => c.id);

describe('buildQueue with a manual position', () => {
	const alpha = (id: string, over = {}) =>
		makeCard({ id, created_ms: Number(id.slice(1)), ...over });
	const beta = (id: string, over = {}) =>
		makeCard({
			id,
			created_ms: Number(id.slice(1)),
			source: { agent: 'codex', cwd: '/work/beta' },
			...over,
		});

	it('puts moved cards in sections above and below every project group', () => {
		const groups = buildQueue([
			alpha('a1'),
			beta('b2'),
			alpha('a3', { manual_rank: -1 }),
			beta('b4', { manual_rank: 1 }),
		]);
		expect(groups.map((g) => g.pinned ?? g.label)).toEqual([
			'top',
			'alpha',
			'beta',
			'bottom',
		]);
		expect(ids(flattenQueue(groups))).toEqual(['a3', 'a1', 'b2', 'b4']);
	});

	it('orders each section by rank, the last moved first at the top', () => {
		const groups = buildQueue([
			alpha('a1', { manual_rank: -1 }),
			alpha('a2', { manual_rank: -2 }),
			alpha('a3', { manual_rank: 1 }),
			alpha('a4', { manual_rank: 2 }),
			alpha('a5'),
		]);
		expect(ids(flattenQueue(groups))).toEqual(['a2', 'a1', 'a5', 'a3', 'a4']);
	});

	it('keeps the bottom section above groups with nothing pending', () => {
		const groups = buildQueue([
			alpha('a1', { state: 'answered' }),
			beta('b2'),
			beta('b3', { manual_rank: 1 }),
		]);
		expect(groups.map((g) => g.pinned ?? g.label)).toEqual([
			'beta',
			'bottom',
			'alpha',
		]);
	});

	it('does not pin a finished card and lets new cards land by priority', () => {
		const groups = buildQueue([
			alpha('a1', { state: 'answered', manual_rank: -1 }),
			alpha('a2', { priority: 'low' }),
			alpha('a3', { priority: 'urgent' }),
			alpha('a4', { manual_rank: 1 }),
		]);
		expect(ids(flattenQueue(groups))).toEqual(['a3', 'a2', 'a1', 'a4']);
	});
});

describe('queue filter', () => {
	const labels = {
		kind: (k: string) => k,
		priority: (p: string) => p,
	};
	const cards = [
		makeCard({ id: 'a', kind: 'review', priority: 'high' }),
		makeCard({
			id: 'b',
			kind: 'decision',
			source: { agent: 'codex', cwd: '/work/beta' },
		}),
		makeCard({ id: 'c', kind: 'decision', priority: 'high' }),
		makeCard({ id: 'd', kind: 'check', state: 'answered' }),
	];

	it('is off when empty and passes every card', () => {
		expect(filterActive(emptyFilter())).toBe(false);
		expect(applyFilter(cards, emptyFilter())).toBe(cards);
	});

	it('ORs values inside one dimension and ANDs the dimensions', () => {
		const f = { ...emptyFilter(), kinds: ['review', 'decision'] };
		expect(ids(applyFilter(cards, f))).toEqual(['a', 'b', 'c']);
		expect(ids(applyFilter(cards, { ...f, priorities: ['high'] }))).toEqual([
			'a',
			'c',
		]);
		expect(
			ids(applyFilter(cards, { ...f, groups: ['cwd:/work/beta'] })),
		).toEqual(['b']);
	});

	it('offers kinds, priorities and projects of pending cards with counts', () => {
		const options = filterOptions(cards, emptyFilter(), labels);
		expect(options.kinds).toEqual([
			{ value: 'decision', label: 'decision', count: 2 },
			{ value: 'review', label: 'review', count: 1 },
		]);
		expect(options.priorities.map((o) => o.value)).toEqual(['high', 'medium']);
		expect(options.groups.map((o) => [o.label, o.count])).toEqual([
			['alpha', 2],
			['beta', 1],
		]);
	});

	it('keeps a selected value visible with a zero count after its cards are gone', () => {
		const options = filterOptions(
			cards,
			{ ...emptyFilter(), kinds: ['check'], groups: ['cwd:/work/gone'] },
			labels,
		);
		expect(options.kinds.find((o) => o.value === 'check')?.count).toBe(0);
		expect(options.groups.find((o) => o.value === 'cwd:/work/gone')).toEqual({
			value: 'cwd:/work/gone',
			label: 'gone',
			count: 0,
		});
	});

	it('tells projects with the same folder name apart by their path', () => {
		const options = filterOptions(
			[
				makeCard({ id: 'x', source: { agent: 'a', cwd: '/one/ui' } }),
				makeCard({ id: 'y', source: { agent: 'a', cwd: '/two/ui' } }),
			],
			emptyFilter(),
			labels,
		);
		expect(options.groups.map((o) => o.value)).toEqual([
			'cwd:/one/ui',
			'cwd:/two/ui',
		]);
	});

	it('jumps to the first match when only chips are active', () => {
		const order = [
			makeCard({ id: 'p', state: 'deferred' }),
			makeCard({ id: 'q' }),
		];
		expect(selectionAfterFilter(order, '')).toBe('q');
		expect(selectionAfterFilter(order, '', true)).toBe('p');
	});
});
