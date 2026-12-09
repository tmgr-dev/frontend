import { buildQueue, flattenQueue } from '../queue';
import type { QueueSort } from '../sort';
import { parseSort } from '../sort';
import { makeCard } from './fixtures';

const ids = (sort: QueueSort, cards = fixture()) =>
	flattenQueue(buildQueue(cards, sort)).map((c) => c.id);

const fixture = () => [
	makeCard({
		id: 'a',
		title: 'banana',
		priority: 'low',
		created_ms: 300,
		updated_ms: 900,
		source: { agent: 'x', cwd: '/w/one' },
	}),
	makeCard({
		id: 'b',
		title: 'Apple 10',
		priority: 'urgent',
		created_ms: 100,
		source: { agent: 'x', cwd: '/w/two' },
	}),
	makeCard({
		id: 'c',
		title: 'apple 2',
		priority: 'high',
		created_ms: 200,
		updated_ms: 500,
		source: { agent: 'x', cwd: '/w/one' },
	}),
	makeCard({
		id: 'd',
		title: 'cherry',
		priority: 'high',
		created_ms: 50,
		source: { agent: 'x', cwd: '/w/two' },
	}),
];

describe('buildQueue sort', () => {
	it('priority asc is urgent first, ties by default order', () => {
		expect(ids({ key: 'priority', dir: 'asc' })).toEqual(['b', 'd', 'c', 'a']);
	});

	it('priority desc is low first', () => {
		expect(ids({ key: 'priority', dir: 'desc' })).toEqual(['a', 'd', 'c', 'b']);
	});

	it('created desc is newest first, asc is oldest first', () => {
		expect(ids({ key: 'created', dir: 'desc' })).toEqual(['a', 'c', 'b', 'd']);
		expect(ids({ key: 'created', dir: 'asc' })).toEqual(['d', 'b', 'c', 'a']);
	});

	it('updated falls back to created_ms', () => {
		expect(ids({ key: 'updated', dir: 'desc' })).toEqual(['a', 'c', 'b', 'd']);
		expect(ids({ key: 'updated', dir: 'asc' })).toEqual(['d', 'b', 'c', 'a']);
	});

	it('title is case-insensitive and numeric-aware', () => {
		expect(ids({ key: 'title', dir: 'asc' })).toEqual(['c', 'b', 'a', 'd']);
		expect(ids({ key: 'title', dir: 'desc' })).toEqual(['d', 'a', 'b', 'c']);
	});

	it('mixes cards of different groups in one flat list', () => {
		const groups = buildQueue(fixture(), { key: 'priority', dir: 'asc' });
		expect(groups).toHaveLength(1);
		expect(groups[0].flat).toBe(true);
	});

	it('breaks ties by the default order, stably', () => {
		const cards = [
			makeCard({ id: 'z', title: 'same', created_ms: 2 }),
			makeCard({ id: 'y', title: 'same', created_ms: 1 }),
			makeCard({ id: 'x', title: 'same', created_ms: 1 }),
		];
		expect(ids({ key: 'title', dir: 'asc' }, cards)).toEqual(['x', 'y', 'z']);
		expect(ids({ key: 'title', dir: 'desc' }, cards)).toEqual(['x', 'y', 'z']);
	});

	it('keeps pins on top and bottom, done cards last', () => {
		const cards = [
			...fixture(),
			makeCard({ id: 'p', title: 'zzz', manual_rank: -1 }),
			makeCard({ id: 'q', title: 'zzz', manual_rank: 1 }),
			makeCard({ id: 'done', title: 'aaa', state: 'answered' }),
		];
		expect(ids({ key: 'title', dir: 'asc' }, cards)).toEqual([
			'p',
			'c',
			'b',
			'a',
			'd',
			'q',
			'done',
		]);
	});

	it('default key keeps the grouped layout', () => {
		const groups = buildQueue(fixture());
		expect(groups.every((g) => !g.flat)).toBe(true);
		expect(groups).toHaveLength(2);
	});
});

describe('parseSort', () => {
	it('accepts a valid value', () => {
		expect(parseSort({ key: 'title', dir: 'desc' })).toEqual({
			key: 'title',
			dir: 'desc',
		});
	});

	it('repairs a bad dir to the key natural one', () => {
		expect(parseSort({ key: 'created', dir: 'x' })).toEqual({
			key: 'created',
			dir: 'desc',
		});
		expect(parseSort({ key: 'priority' })).toEqual({
			key: 'priority',
			dir: 'asc',
		});
	});

	it.each([null, undefined, 5, {}, { key: 'nope' }])('rejects %p', (v) => {
		expect(parseSort(v)).toBeNull();
	});
});
