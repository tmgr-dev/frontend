import { createPairingStore } from '../pairingStore';
import { bindManagerResync } from '../resync';
import { createManagerStore } from '../store';
import type { ManagerMachine, RoomInfo } from '../types';

const flush = () => new Promise<void>((r) => setTimeout(r, 0));

const deferred = <T>() => {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((r) => {
		resolve = r;
	});
	return { promise, resolve };
};

describe('bindManagerResync', () => {
	it('runs a catch-up refresh after attaching and responds to resync events', async () => {
		const handlers: Array<() => void> = [];
		const off = jest.fn();
		const sub = deferred<() => void>();
		const refresh = jest.fn();

		const stop = bindManagerResync((fn) => {
			handlers.push(fn);
			return sub.promise;
		}, refresh);

		expect(refresh).not.toHaveBeenCalled();
		sub.resolve(off);
		await flush();
		expect(refresh).toHaveBeenCalledTimes(1);

		handlers[0]?.();
		expect(refresh).toHaveBeenCalledTimes(2);

		stop();
		expect(off).toHaveBeenCalledTimes(1);
		handlers[0]?.();
		expect(refresh).toHaveBeenCalledTimes(2);
	});

	it('skips catch-up and tears down listener when unmounted before subscribe resolves', async () => {
		const off = jest.fn();
		const sub = deferred<() => void>();
		const refresh = jest.fn();

		const stop = bindManagerResync(() => sub.promise, refresh);
		stop();
		sub.resolve(off);
		await flush();

		expect(refresh).not.toHaveBeenCalled();
		expect(off).toHaveBeenCalledTimes(1);
	});
});

describe('out-of-order refresh guards', () => {
	it('ignores stale refreshMachines completion after a newer resync wins', async () => {
		const first = deferred<ManagerMachine[]>();
		const second = deferred<ManagerMachine[]>();
		const machines = jest
			.fn<Promise<ManagerMachine[]>, []>()
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);
		const store = createPairingStore({
			pair: jest.fn(async () => null),
			machines,
		});

		const p1 = store.refreshMachines();
		const p2 = store.refreshMachines();

		second.resolve([
			{
				machine: 'mx_studio',
				label: 'Mac Studio',
				role: 'sub',
				followers: [],
				local: false,
			},
		]);
		await p2;
		expect(store.machines).toHaveLength(1);
		expect(store.machines[0].label).toBe('Mac Studio');

		first.resolve([]);
		await p1;
		expect(store.machines).toHaveLength(1);
		expect(store.machines[0].label).toBe('Mac Studio');
	});

	it('ignores stale loadRooms completion after a newer resync wins', async () => {
		const first = deferred<RoomInfo[]>();
		const second = deferred<RoomInfo[]>();
		const rooms = jest
			.fn<Promise<RoomInfo[]>, []>()
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);

		const store = createManagerStore({
			rooms,
			history: jest.fn(async () => []),
			send: jest.fn(async () => {
				throw new Error('unused');
			}),
			search: jest.fn(async () => []),
			commands: jest.fn(async () => []),
			queued: jest.fn(async () => []),
			cancel: jest.fn(async () => false),
			agentModels: jest.fn(async () => []),
			audit: jest.fn(async () => []),
			spawn: jest.fn(async () => undefined),
			switchAgent: jest.fn(async () => ({ new_session: { id: 's2' } })),
			stop: jest.fn(async () => ({ exited: true })),
			remove: jest.fn(async () => undefined),
			onMessage: jest.fn(async () => () => undefined),
			onActivity: jest.fn(async () => () => undefined),
		});

		const stale: RoomInfo = {
			room: { kind: 'session', machine: 'mx_studio', session: 's_1' },
			title: 's_1',
			local: false,
		};
		const fresh: RoomInfo = {
			...stale,
			title: 'Fix remote index',
			agent: 'claude-code',
			state: 'working',
		};

		const p1 = store.loadRooms();
		const p2 = store.loadRooms();

		second.resolve([fresh]);
		await p2;
		expect(store.rooms[0].title).toBe('Fix remote index');
		expect(store.rooms[0].agent).toBe('claude-code');

		first.resolve([stale]);
		await p1;
		expect(store.rooms[0].title).toBe('Fix remote index');
		expect(store.rooms[0].agent).toBe('claude-code');
	});
});
