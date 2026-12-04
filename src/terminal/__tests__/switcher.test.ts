import {
	buildItems,
	cwdTail,
	filterItems,
	fuzzyScore,
	type MachineEntry,
} from '../switcher';
import type { ShellSession } from '../types';

const session = (id: string, name: string, cwd: string): ShellSession => ({
	id,
	name,
	cwd,
	state: { kind: 'working', sinceMs: 0, detail: null },
	createdMs: 0,
	program: [],
	shell: null,
});

const machines: MachineEntry[] = [
	{ id: 'local', name: 'This Mac', enabled: true },
	{ id: 'studio', name: 'Mac Studio', enabled: false },
];

const items = buildItems(
	[
		session('a', 'server', '/work/api'),
		session('b', 'build', '/work/web'),
		session('c', 'notes', '/home/server-docs'),
	],
	machines,
);

describe('terminal switcher', () => {
	it('shows everything for an empty query, sessions first', () => {
		expect(filterItems(items, '').map((i) => i.id)).toEqual([
			'a',
			'b',
			'c',
			'local',
		]);
	});

	it('only offers enabled machines', () => {
		expect(items.filter((i) => i.kind === 'machine')).toHaveLength(1);
	});

	it('ranks prefix over substring over subsequence', () => {
		expect(fuzzyScore('ser', 'server')!).toBeGreaterThan(
			fuzzyScore('ser', 'observer')!,
		);
		expect(fuzzyScore('ser', 'observer')!).toBeGreaterThan(
			fuzzyScore('ser', 'sxexr')!,
		);
		expect(fuzzyScore('zzz', 'server')).toBeNull();
	});

	it('matches by name and by working folder', () => {
		expect(filterItems(items, 'server').map((i) => i.id)).toEqual(['a', 'c']);
		expect(filterItems(items, 'web').map((i) => i.id)).toEqual(['b']);
	});

	it('finds the machine entry', () => {
		const found = filterItems(items, 'this mac');
		expect(found[0]).toMatchObject({
			kind: 'machine',
			label: 'New terminal on This Mac',
		});
	});

	it('returns nothing when no entry matches', () => {
		expect(filterItems(items, 'qqq')).toEqual([]);
	});

	it('shortens a folder to its last two segments', () => {
		expect(cwdTail('/home/u/projects/app')).toBe('projects/app');
		expect(cwdTail('/')).toBe('/');
		expect(cwdTail('/tmp')).toBe('tmp');
	});
});
