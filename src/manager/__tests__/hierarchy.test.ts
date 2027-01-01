import {
	ACTIVE_SUBAGENT_WINDOW_MS,
	buildHierarchy,
	buildSessionChain,
	buildSubagentTree,
	flattenSubagentTree,
	isSubagentActive,
	needsHandoff,
	partitionSubagents,
} from '../hierarchy';
import type { ManagerMachine, RoomInfo, SubagentNode } from '../types';

const mgr = (machine: string): RoomInfo => ({
	room: { kind: 'manager', machine },
	title: 'Manager',
});
const ses = (machine: string, session: string): RoomInfo => ({
	room: { kind: 'session', machine, session },
	title: session,
	agent: 'claude',
});

describe('buildHierarchy', () => {
	it('puts the top machine first with its manager and sessions', () => {
		const machines: ManagerMachine[] = [
			{ machine: 'studio', role: 'sub' },
			{ machine: 'mac', role: 'top', label: 'This Mac' },
		];
		const nodes = buildHierarchy(
			[mgr('studio'), ses('studio', 's2'), mgr('mac'), ses('mac', 's1')],
			machines,
		);
		expect(nodes.map((n) => n.machine)).toEqual(['mac', 'studio']);
		expect(nodes[0]).toMatchObject({ main: true, label: 'This Mac' });
		expect(nodes[0].manager?.room.machine).toBe('mac');
		expect(nodes[1].main).toBe(false);
		expect(nodes[1].sessions).toHaveLength(1);
	});

	it('assigns no roles without machine data', () => {
		const nodes = buildHierarchy([ses('a', 's0'), mgr('b'), mgr('c')]);
		expect(nodes.every((n) => !n.roles)).toBe(true);
		expect(nodes.find((n) => n.machine === 'a')?.manager).toBeNull();
	});

	it('never makes a sub machine main when the top has no rooms', () => {
		const nodes = buildHierarchy(
			[mgr('studio')],
			[
				{ machine: 'mac', role: 'top' },
				{ machine: 'studio', role: 'sub' },
			],
		);
		expect(nodes[0]).toMatchObject({ machine: 'studio', main: false });
	});

	it('is empty for no rooms', () => {
		expect(buildHierarchy([])).toEqual([]);
	});
});

describe('needsHandoff', () => {
	it('triggers only above 180k', () => {
		expect(needsHandoff(180_000)).toBe(false);
		expect(needsHandoff(180_001)).toBe(true);
		expect(needsHandoff(undefined)).toBe(false);
	});
});

describe('buildSessionChain', () => {
	it('returns only Main Manager -> Sub-manager -> active session without sibling sessions', () => {
		const machines: ManagerMachine[] = [
			{ machine: 'mac', role: 'top', label: 'MacBook' },
			{ machine: 'studio', role: 'sub', label: 'Mac Studio' },
			{ machine: 'spark', role: 'sub', label: 'Spark' },
		];
		const rooms: RoomInfo[] = [
			mgr('mac'),
			ses('mac', 'mac-sibling'),
			mgr('studio'),
			ses('studio', 'studio-active'),
			ses('studio', 'studio-sibling'),
			mgr('spark'),
			ses('spark', 'spark-sibling'),
		];
		const chain = buildSessionChain(
			rooms,
			machines,
			'session:studio:studio-active',
		);
		expect(chain.mainNode?.machine).toBe('mac');
		expect(chain.subNode?.machine).toBe('studio');
		expect(chain.activeSession?.room.session).toBe('studio-active');
	});

	it('omits subNode when the active session runs on the main machine', () => {
		const machines: ManagerMachine[] = [
			{ machine: 'mac', role: 'top', label: 'MacBook' },
			{ machine: 'studio', role: 'sub', label: 'Mac Studio' },
		];
		const rooms: RoomInfo[] = [
			mgr('mac'),
			ses('mac', 's1'),
			mgr('studio'),
			ses('studio', 's2'),
		];
		const chain = buildSessionChain(rooms, machines, 'session:mac:s1');
		expect(chain.mainNode?.machine).toBe('mac');
		expect(chain.subNode).toBeNull();
		expect(chain.activeSession?.room.session).toBe('s1');
	});
});

describe('buildSubagentTree', () => {
	it('nests child subagents under their parent and flattens with depth', () => {
		const nodes: SubagentNode[] = [
			{ id: 'c1', role: 'Lead', agent: 'agy', status: 'running' },
			{
				id: 'gc1',
				parent_id: 'c1',
				role: 'Helper',
				agent: 'agy',
				status: 'idle',
			},
			{ id: 'c2', role: 'Reviewer', agent: 'agy', status: 'done' },
		];
		const flat = flattenSubagentTree(buildSubagentTree(nodes));
		expect(flat.map((item) => [item.node.id, item.depth])).toEqual([
			['c1', 0],
			['gc1', 1],
			['c2', 0],
		]);
	});
});

describe('isSubagentActive & partitionSubagents', () => {
	const now = 1_700_000_000_000;
	const MIN = 60_000;
	const DAY = 24 * 60 * MIN;

	it('treats live statuses and nodes updated within 15m as active', () => {
		expect(
			isSubagentActive(
				{
					id: 'r1',
					role: 'Runner',
					agent: 'agy',
					status: 'running',
					last_step_ms: now - 2 * DAY,
				},
				now,
			),
		).toBe(true);
		expect(
			isSubagentActive(
				{
					id: 'f1',
					role: 'Fresh',
					agent: 'agy',
					status: 'done',
					last_step_ms: now - 1 * MIN,
				},
				now,
			),
		).toBe(true);
		expect(
			isSubagentActive(
				{
					id: 'edge',
					role: 'Edge',
					agent: 'agy',
					status: 'idle',
					last_step_ms: now - ACTIVE_SUBAGENT_WINDOW_MS,
				},
				now,
			),
		).toBe(true);
		expect(
			isSubagentActive(
				{
					id: 'old',
					role: 'Old',
					agent: 'agy',
					status: 'done',
					last_step_ms: now - ACTIVE_SUBAGENT_WINDOW_MS - 1,
				},
				now,
			),
		).toBe(false);
		expect(
			isSubagentActive(
				{ id: 'no-ts', role: 'NoTs', agent: 'agy', status: 'idle' },
				now,
			),
		).toBe(false);
	});

	it('partitions active vs expired newest-first and keeps parent chains of active children', () => {
		const nodes: SubagentNode[] = [
			{
				id: 'old-7d',
				role: 'Ancient Worker',
				agent: 'agy',
				status: 'done',
				last_step_ms: now - 7 * DAY,
			},
			{
				id: 'parent-old',
				role: 'Coordinator',
				agent: 'agy',
				status: 'idle',
				last_step_ms: now - 2 * DAY,
			},
			{
				id: 'child-active',
				parent_id: 'parent-old',
				role: 'Fresh Worker',
				agent: 'agy',
				status: 'done',
				last_step_ms: now - 1 * MIN,
			},
			{
				id: 'child-expired',
				parent_id: 'parent-old',
				role: 'Old Sibling',
				agent: 'agy',
				status: 'done',
				last_step_ms: now - 6 * DAY,
			},
			{
				id: 'live-older',
				role: 'Long Runner',
				agent: 'agy',
				status: 'running',
				last_step_ms: now - 5 * MIN,
			},
		];

		const { active, expired } = partitionSubagents(nodes, now);
		expect(active.map((i) => [i.node.id, i.depth])).toEqual([
			['parent-old', 0],
			['child-active', 1],
			['live-older', 0],
		]);
		expect(expired.map((i) => [i.node.id, i.depth])).toEqual([
			['child-expired', 0],
			['old-7d', 0],
		]);
	});
});
