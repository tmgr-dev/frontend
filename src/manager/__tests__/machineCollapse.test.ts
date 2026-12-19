import {
	hiddenCount,
	loadCollapsed,
	loadCollapsedActive,
	loadGroupByMachine,
	loadPinnedRooms,
	parseCollapsed,
	saveCollapsed,
	saveCollapsedActive,
	saveGroupByMachine,
	savePinnedRooms,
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

describe('collapsedActive and pinnedRooms persistence', () => {
	it('round-trips collapsedActive and survives broken storage', () => {
		const storage = memory();
		expect(loadCollapsedActive(storage)).toEqual([]);
		saveCollapsedActive(['', 'srv'], storage);
		expect(loadCollapsedActive(storage)).toEqual(['', 'srv']);
		const broken: CollapseStorage = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			},
		};
		expect(loadCollapsedActive(broken)).toEqual([]);
		expect(() => saveCollapsedActive([''], broken)).not.toThrow();
		expect(loadCollapsedActive(null)).toEqual([]);
	});

	it('round-trips pinnedRooms and survives broken storage', () => {
		const storage = memory();
		expect(loadPinnedRooms(storage)).toEqual([]);
		savePinnedRooms(['session/mac/s1', 'session/srv/s2'], storage);
		expect(loadPinnedRooms(storage)).toEqual([
			'session/mac/s1',
			'session/srv/s2',
		]);
		const broken: CollapseStorage = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			},
		};
		expect(loadPinnedRooms(broken)).toEqual([]);
		expect(() => savePinnedRooms(['session/mac/s1'], broken)).not.toThrow();
		expect(loadPinnedRooms(null)).toEqual([]);
	});

	it('survives a throwing global localStorage getter', () => {
		const desc = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			get() {
				throw new Error('storage disabled');
			},
		});
		try {
			expect(loadCollapsedActive()).toEqual([]);
			expect(() => saveCollapsedActive([''])).not.toThrow();
			expect(loadPinnedRooms()).toEqual([]);
			expect(() => savePinnedRooms(['session/mac/s1'])).not.toThrow();
		} finally {
			if (desc) Object.defineProperty(globalThis, 'localStorage', desc);
			else delete (globalThis as { localStorage?: unknown }).localStorage;
		}
	});
});
