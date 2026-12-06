import { groupHits } from '../searchGroups';
import type { ChatMessage, RoomRef } from '../types';

const NOW = new Date(2026, 11, 6, 15, 0).getTime();
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const roomA: RoomRef = { kind: 'session', machine: 'mac', session: 'a' };
const roomB: RoomRef = { kind: 'session', machine: 'mac', session: 'b' };
const roomM: RoomRef = { kind: 'manager', machine: 'mac' };

const hit = (id: string, room: RoomRef, ts: number): ChatMessage =>
	({
		v: 1,
		id,
		room,
		author: { kind: 'session', id: 's', agent: 'claude' },
		ts_ms: ts,
		kind: 'text',
		body_md: id,
	}) as ChatMessage;

describe('groupHits', () => {
	it('returns no sections for empty input', () => {
		expect(groupHits([], NOW)).toEqual([]);
	});

	it('puts many hits of one room into a single group with a count', () => {
		const sections = groupHits(
			[
				hit('1', roomA, NOW - HOUR),
				hit('2', roomA, NOW - 2 * HOUR),
				hit('3', roomA, NOW - 3 * HOUR),
			],
			NOW,
		);
		expect(sections).toHaveLength(1);
		expect(sections[0].kind).toBe('today');
		expect(sections[0].groups).toHaveLength(1);
		expect(sections[0].groups[0].hits.map((h) => h.id)).toEqual([
			'1',
			'2',
			'3',
		]);
		expect(sections[0].groups[0].newestTs).toBe(NOW - HOUR);
	});

	it('keeps hits inside a group in the given order even if timestamps differ', () => {
		const sections = groupHits(
			[hit('late', roomA, NOW - HOUR), hit('early', roomA, NOW - 5 * HOUR)],
			NOW,
		);
		expect(sections[0].groups[0].hits.map((h) => h.id)).toEqual([
			'late',
			'early',
		]);
	});

	it('splits rooms into today, yesterday and earlier sections', () => {
		const sections = groupHits(
			[
				hit('t', roomA, NOW - HOUR),
				hit('y', roomB, NOW - DAY - HOUR),
				hit('e', roomM, NOW - 3 * DAY),
			],
			NOW,
		);
		expect(sections.map((s) => s.kind)).toEqual([
			'today',
			'yesterday',
			'earlier',
		]);
		expect(sections.map((s) => s.groups[0].roomKey)).toEqual([
			'session:mac:a',
			'session:mac:b',
			'manager:mac',
		]);
	});

	it('orders groups by newest hit descending and sections by that group day', () => {
		const sections = groupHits(
			[
				hit('old-b', roomB, NOW - 4 * DAY),
				hit('mid-a', roomA, NOW - 2 * HOUR),
				hit('new-b', roomB, NOW - 30 * 60_000),
				hit('yest-m', roomM, NOW - DAY - 2 * HOUR),
			],
			NOW,
		);
		expect(sections.map((s) => s.kind)).toEqual(['today', 'yesterday']);
		expect(sections[0].groups.map((g) => g.roomKey)).toEqual([
			'session:mac:b',
			'session:mac:a',
		]);
		expect(sections[0].groups[0].hits.map((h) => h.id)).toEqual([
			'old-b',
			'new-b',
		]);
		expect(sections[1].groups.map((g) => g.roomKey)).toEqual(['manager:mac']);
	});

	it('counts hits per group across all sections', () => {
		const sections = groupHits(
			[
				hit('1', roomA, NOW - HOUR),
				hit('2', roomA, NOW - 2 * DAY),
				hit('3', roomB, NOW - 2 * DAY),
			],
			NOW,
		);
		const counts = sections.flatMap((s) =>
			s.groups.map((g) => [g.roomKey, g.hits.length]),
		);
		expect(counts).toEqual([
			['session:mac:a', 2],
			['session:mac:b', 1],
		]);
	});
});
