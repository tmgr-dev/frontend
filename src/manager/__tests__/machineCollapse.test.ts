import {
	hiddenCount,
	loadCollapsed,
	loadGroupByMachine,
	parseCollapsed,
	saveCollapsed,
	saveGroupByMachine,
	toggleCollapsed,
	type CollapseStorage,
} from '../machineCollapse';
import type { RoomInfo } from '../types';

const room = (kind: 'manager' | 'session', session = 's'): RoomInfo => ({
	room:
		kind === 'manager'
			? { kind, machine: 'm' }
			: { kind, machine: 'm', session },
	title: session,
});

const memory = (initial?: string): CollapseStorage & { raw: () => unknown } => {
	let value = initial ?? null;
	return {
		getItem: () => value,
		setItem: (_k, v) => {
			value = v;
		},
		raw: () => value,
	};
};

describe('machineCollapse', () => {
	it('toggles a machine in and out of the set without mutating', () => {
		const start = ['a'];
		expect(toggleCollapsed(start, 'b')).toEqual(['a', 'b']);
		expect(toggleCollapsed(['a', 'b'], 'a')).toEqual(['b']);
		expect(start).toEqual(['a']);
	});

	it('parses stored values defensively', () => {
		expect(parseCollapsed(null)).toEqual([]);
		expect(parseCollapsed('not json')).toEqual([]);
		expect(parseCollapsed('{"a":1}')).toEqual([]);
		expect(parseCollapsed('["a",1,"a","b"]')).toEqual(['a', 'b']);
	});

	it('counts only sessions as hidden', () => {
		expect(
			hiddenCount([
				room('manager'),
				room('session', 'a'),
				room('session', 'b'),
			]),
		).toBe(2);
		expect(hiddenCount([room('manager')])).toBe(0);
	});

	it('round-trips through storage and survives a throwing one', () => {
		const storage = memory();
		saveCollapsed(['x', 'y'], storage);
		expect(loadCollapsed(storage)).toEqual(['x', 'y']);
		const broken: CollapseStorage = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			},
		};
		expect(loadCollapsed(broken)).toEqual([]);
		expect(() => saveCollapsed(['x'], broken)).not.toThrow();
		expect(loadCollapsed(null)).toEqual([]);
	});
});

describe('groupByMachine preference', () => {
	it('defaults to grouped when nothing or garbage is stored', () => {
		expect(loadGroupByMachine(memory())).toBe(true);
		expect(loadGroupByMachine(memory('maybe'))).toBe(true);
		expect(loadGroupByMachine(null)).toBe(true);
	});

	it('round-trips the flat choice', () => {
		const storage = memory();
		saveGroupByMachine(false, storage);
		expect(loadGroupByMachine(storage)).toBe(false);
		saveGroupByMachine(true, storage);
		expect(loadGroupByMachine(storage)).toBe(true);
	});
});
