import { createLayout, deserializeLayout, setSession } from '../layout';
import {
	createListGuard,
	groupMachines,
	heldMachines,
	loadMachines,
	LOCAL_MACHINE,
	machineListFresh,
	MAX_RESTORE_ATTEMPTS,
	restoreDue,
	settledMachines,
	submitNewTerminal,
	type NewTerminalForm,
} from '../machines';
import { buildItems } from '../switcher';
import { emptyTabs, newTab, restoreTabs } from '../tabsStore';
import type { ShellMachine, ShellSession } from '../types';

const studio: ShellMachine = {
	id: 'link:studio',
	name: 'studio',
	local: false,
	enabled: true,
};
const off: ShellMachine = {
	id: 'link:off',
	name: 'off',
	local: false,
	enabled: false,
	reason:
		'Remote shells are off on off. On off, run: tmgr link scope <leader> --allow-shell',
};
const old: ShellMachine = {
	id: 'link:old',
	name: 'old',
	local: false,
	enabled: false,
	reason:
		'Update tmgr on this Mac to use remote shells (needs 1.0.225 or newer).',
};

const session = (id: string, machine?: string): ShellSession => ({
	id,
	machine,
	name: `n-${id}`,
	cwd: '/work/x',
	state: { kind: 'working', sinceMs: 0, detail: null },
	createdMs: 0,
	program: [],
	shell: null,
});

const form = (over: Partial<NewTerminalForm> = {}): NewTerminalForm => ({
	machine: 'local',
	cwd: '~',
	command: '',
	pin: '',
	error: null,
	busy: false,
	...over,
});
const size = { cols: 80, rows: 24 };

describe('machines', () => {
	it('renders one group per machine with its own sessions', () => {
		const groups = groupMachines(
			[LOCAL_MACHINE, studio],
			[session('a'), session('b', 'local'), session('c', 'link:studio')],
		);
		expect(groups.map((g) => g.machine.name)).toEqual(['This Mac', 'studio']);
		expect(groups[0].sessions.map((s) => s.id)).toEqual(['a', 'b']);
		expect(groups[1].sessions.map((s) => s.id)).toEqual(['c']);
	});

	it('disabled machine shows its reason as title and hint', () => {
		const [, a, b] = groupMachines([LOCAL_MACHINE, off, old], []);
		expect(a.plusTitle).toBe(off.reason);
		expect(a.hint).toBe(off.reason);
		expect(b.hint).toBe(old.reason);
		expect(groupMachines([LOCAL_MACHINE], [])[0].hint).toBeNull();
	});

	it('falls back to This Mac when the call fails', async () => {
		expect(await loadMachines(() => Promise.reject(new Error('x')))).toEqual([
			LOCAL_MACHINE,
		]);
		expect(await loadMachines(async () => [studio])).toEqual([
			LOCAL_MACHINE,
			studio,
		]);
	});
});

describe('new terminal submit', () => {
	it('local create sends no pin and no machine', async () => {
		const create = jest.fn(async () => session('l'));
		const f = form({ pin: 'stray' });
		await submitNewTerminal(f, [LOCAL_MACHINE], size, create);
		expect(create).toHaveBeenCalledWith({
			cwd: '~',
			command: undefined,
			...size,
		});
		expect(f.pin).toBe('');
	});

	it('remote create passes pin and machine, clears pin on success', async () => {
		const create = jest.fn(async () => session('r'));
		const f = form({ machine: studio.id, cwd: '/srv', pin: '1234' });
		const got = await submitNewTerminal(
			f,
			[LOCAL_MACHINE, studio],
			size,
			create,
		);
		expect(create).toHaveBeenCalledWith({
			machine: studio.id,
			pin: '1234',
			cwd: '/srv',
			command: undefined,
			...size,
		});
		expect(got?.machine).toBe(studio.id);
		expect(f.pin).toBe('');
	});

	it('clears pin on failure, shows the backend message, never retries', async () => {
		const create = jest.fn(async () => {
			throw 'Too many wrong PINs. studio has locked remote shells for now.';
		});
		const f = form({ machine: studio.id, cwd: '/srv', pin: '1234' });
		const got = await submitNewTerminal(
			f,
			[LOCAL_MACHINE, studio],
			size,
			create,
		);
		expect(got).toBeNull();
		expect(f.pin).toBe('');
		expect(f.error).toContain('Too many wrong PINs');
		expect(f.busy).toBe(false);
		expect(create).toHaveBeenCalledTimes(1);
	});

	it('requires a pin and a path for remote, and an enabled machine', async () => {
		const create = jest.fn(async () => session('r'));
		const ms = [LOCAL_MACHINE, studio, off];
		const noPin = form({ machine: studio.id, cwd: '/srv' });
		await submitNewTerminal(noPin, ms, size, create);
		expect(noPin.error).toBe('Enter the PIN of studio.');
		const noCwd = form({ machine: studio.id, cwd: ' ', pin: '1' });
		await submitNewTerminal(noCwd, ms, size, create);
		expect(noCwd.error).toBe('Enter an absolute path on studio.');
		const disabled = form({ machine: off.id, cwd: '/a', pin: '1' });
		await submitNewTerminal(disabled, ms, size, create);
		expect(disabled.error).toBe(off.reason);
		expect(create).not.toHaveBeenCalled();
	});
});

describe('new terminal submit edge cases', () => {
	it('shows an error and never falls back to This Mac when the machine is gone', async () => {
		const create = jest.fn(async () => session('r'));
		const f = form({ machine: 'link:gone', cwd: '/srv', pin: '1234' });
		const got = await submitNewTerminal(f, [LOCAL_MACHINE], size, create);
		expect(got).toBeNull();
		expect(f.error).toBe(
			'That machine is no longer available. Pick another one.',
		);
		expect(f.pin).toBe('');
		expect(create).not.toHaveBeenCalled();
	});

	it('clears the pin even when a submit is already in flight', async () => {
		const create = jest.fn(async () => session('r'));
		const f = form({
			machine: studio.id,
			cwd: '/srv',
			pin: '1234',
			busy: true,
		});
		expect(
			await submitNewTerminal(f, [LOCAL_MACHINE, studio], size, create),
		).toBeNull();
		expect(f.pin).toBe('');
		expect(create).not.toHaveBeenCalled();
	});
});

describe('list guard', () => {
	it('lets only one remote list run and at most one per interval', () => {
		let t = 1000;
		const g = createListGuard(30000, () => t);
		const first = g.begin('link:a', true);
		expect(first).not.toBeNull();
		expect(g.begin('link:a', true)).toBeNull();
		g.end('link:a');
		t += 29999;
		expect(g.begin('link:a', true)).toBeNull();
		t += 1;
		expect(g.begin('link:a', true)).not.toBeNull();
		expect(g.begin('link:b', true)).not.toBeNull();
	});

	it('an older list result is not the latest once a newer one began', () => {
		const g = createListGuard();
		const old = g.begin('local', false) as number;
		const fresh = g.begin('local', false) as number;
		expect(g.isLatest('local', old)).toBe(false);
		expect(g.isLatest('local', fresh)).toBe(true);
		expect(g.begin('local', false)).not.toBeNull();
	});
});

describe('remote sessions in layout, tabs and switcher', () => {
	it('switcher lists remote sessions with the machine name', () => {
		const items = buildItems(
			[session('a'), session('c', studio.id)],
			[
				{ id: 'local', name: 'This Mac', enabled: true },
				{ id: studio.id, name: 'studio', enabled: true },
			],
		);
		const remote = items.find((i) => i.id === 'c');
		expect(remote).toMatchObject({
			kind: 'session',
			machine: studio.id,
			detail: 'studio: /work/x',
		});
	});

	it('saved tabs remember the machine of each pane', () => {
		let state = newTab(emptyTabs(), 'c', studio.id);
		state = newTab(state, 'a');
		const restored = restoreTabs(JSON.parse(JSON.stringify(state)), ['a', 'c']);
		expect(restored).toEqual(state);
		const leaf = restored.tabs[0].layout.root;
		expect(leaf).toMatchObject({ session: 'c', machine: studio.id });
		expect('machine' in restored.tabs[1].layout.root).toBe(false);
	});

	it('setSession replaces and drops the machine', () => {
		const l = setSession(createLayout('a'), 'p1', 'c', studio.id);
		expect(l.root).toMatchObject({ machine: studio.id });
		expect('machine' in setSession(l, 'p1', 'a').root).toBe(false);
		expect(
			deserializeLayout({ ...l, root: { ...l.root, machine: 5 } }),
		).toBeNull();
	});

	it('a forced list bypasses the throttle and the in-flight check', () => {
		let t = 0;
		const guard = createListGuard(30000, () => t);
		const first = guard.begin('link:a', true);
		expect(guard.begin('link:a', true)).toBeNull();
		const forced = guard.begin('link:a', true, true);
		expect(forced).not.toBeNull();
		expect(guard.isLatest('link:a', first as number)).toBe(false);
		guard.end('link:a');
		t = 10;
		expect(guard.begin('link:a', true)).toBeNull();
		expect(guard.begin('link:a', true, true)).not.toBeNull();
	});

	it('settles only machines whose list succeeded or that are really gone', () => {
		const list = [LOCAL_MACHINE, studio, off];
		const listed = new Set(['link:studio']);
		const ok = settledMachines(list, listed, true);
		expect(ok('local')).toBe(true);
		expect(ok('link:studio')).toBe(true);
		expect(ok('link:off')).toBe(true);
		expect(ok('link:gone')).toBe(true);
		const failed = settledMachines([LOCAL_MACHINE], new Set(), false);
		expect(failed('link:gone')).toBe(false);
		expect(failed('local')).toBe(true);
	});

	it('a stale list proves nothing and a fresh list is authoritative', () => {
		const stale = { ...LOCAL_MACHINE, stale: true };
		expect(machineListFresh([stale])).toBe(false);
		expect(machineListFresh([LOCAL_MACHINE, studio])).toBe(true);
		const ok = settledMachines([stale], new Set(), machineListFresh([stale]));
		expect(ok('link:gone')).toBe(false);
	});

	it('holds stored panes of disabled machines and, on give-up, of all but the gone ones', () => {
		const list = [LOCAL_MACHINE, studio, off];
		const hold = heldMachines(list, true, false);
		expect(hold('link:off')).toBe(true);
		expect(hold('link:studio')).toBe(false);
		expect(hold('link:gone')).toBe(false);
		expect(heldMachines(list, false, false)('link:off')).toBe(false);
		const all = heldMachines(list, true, true);
		expect(all('link:studio')).toBe(true);
		expect(all('link:gone')).toBe(false);
		expect(all('local')).toBe(false);
		expect(heldMachines([LOCAL_MACHINE], false, true)('link:gone')).toBe(true);
	});

	it('throttles restore retries for poll and focus alike and caps them', () => {
		const base = {
			restored: false,
			restoring: false,
			now: 100000,
			restoreAt: 80000,
			attempts: 1,
		};
		expect(restoreDue(base)).toBe(false);
		expect(restoreDue({ ...base, restoreAt: 60000 })).toBe(true);
		expect(restoreDue({ ...base, restoreAt: 60000, restoring: true })).toBe(
			false,
		);
		expect(restoreDue({ ...base, restoreAt: 60000, restored: true })).toBe(
			false,
		);
		expect(
			restoreDue({ ...base, restoreAt: 0, attempts: MAX_RESTORE_ATTEMPTS }),
		).toBe(false);
	});
});
