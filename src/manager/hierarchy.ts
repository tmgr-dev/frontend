import {
	roomKey,
	type ManagerMachine,
	type RoomInfo,
	type SubagentNode,
} from './types';

export interface HierarchyNode {
	machine: string;
	label: string;
	manager: RoomInfo | null;
	main: boolean;
	roles: boolean;
	sessions: RoomInfo[];
}

export interface SessionChain {
	mainNode: HierarchyNode | null;
	subNode: HierarchyNode | null;
	activeRoom: RoomInfo | null;
	activeSession: RoomInfo | null;
}

export interface SubagentTreeNode {
	node: SubagentNode;
	depth: number;
	children: SubagentTreeNode[];
}

export interface PartitionedSubagents {
	active: SubagentTreeNode[];
	expired: SubagentTreeNode[];
}

export const HANDOFF_TOKENS = 180_000;
export const ACTIVE_SUBAGENT_WINDOW_MS = 15 * 60 * 1000;

const LIVE_SUBAGENT_STATUSES = new Set<string>([
	'running',
	'working',
	'active',
	'waiting',
	'pending',
]);

const subagentActivityMs = (node: SubagentNode): number =>
	node.last_step_ms ?? node.started_at_ms ?? 0;

export const isSubagentActive = (
	node: SubagentNode,
	nowMs: number = Date.now(),
): boolean => {
	if (LIVE_SUBAGENT_STATUSES.has(node.status)) return true;
	const ts = node.last_step_ms ?? node.started_at_ms;
	if (ts === undefined) return false;
	return nowMs - ts <= ACTIVE_SUBAGENT_WINDOW_MS;
};

export const needsHandoff = (tokens?: number): boolean =>
	tokens !== undefined && tokens > HANDOFF_TOKENS;

export const buildHierarchy = (
	rooms: RoomInfo[],
	machines: ManagerMachine[] = [],
): HierarchyNode[] => {
	const known = new Map(machines.map((m) => [m.machine, m]));
	const top =
		machines.find((m) => m.role === 'top') ?? machines.find((m) => m.local);
	const order: string[] = [];
	for (const r of rooms)
		if (!order.includes(r.room.machine)) order.push(r.room.machine);
	const mainId =
		top && order.includes(top.machine)
			? top.machine
			: machines.length
				? rooms.find(
						(r) =>
							r.room.kind === 'manager' &&
							known.get(r.room.machine)?.role !== 'sub',
					)?.room.machine
				: (rooms.find((r) => r.room.kind === 'manager')?.room.machine ??
					order[0]);
	const sorted = [
		...order.filter((id) => id === mainId),
		...order.filter((id) => id !== mainId),
	];
	return sorted.map((machine) => {
		const own = rooms.filter((r) => r.room.machine === machine);
		return {
			machine,
			label: known.get(machine)?.label || machine,
			manager: own.find((r) => r.room.kind === 'manager') ?? null,
			main: machine === mainId,
			roles: machines.length > 0,
			sessions: own.filter((r) => r.room.kind !== 'manager'),
		};
	});
};

export const buildSessionChain = (
	rooms: RoomInfo[],
	machines: ManagerMachine[] = [],
	activeKey: string | null = null,
	fallbackInfo?: RoomInfo,
): SessionChain => {
	const nodes = buildHierarchy(rooms, machines);
	const activeRoom =
		(activeKey ? rooms.find((r) => roomKey(r.room) === activeKey) : null) ??
		fallbackInfo ??
		null;
	if (!activeRoom) {
		return {
			mainNode: null,
			subNode: null,
			activeRoom: null,
			activeSession: null,
		};
	}

	const mainNode = nodes.find((n) => n.main) ?? null;
	const activeMachineNode =
		nodes.find((n) => n.machine === activeRoom.room.machine) ?? null;
	const subNode =
		activeMachineNode && !activeMachineNode.main ? activeMachineNode : null;
	const activeSession = activeRoom.room.kind === 'session' ? activeRoom : null;

	return {
		mainNode,
		subNode,
		activeRoom,
		activeSession,
	};
};

export const buildSubagentTree = (
	nodes: SubagentNode[],
): SubagentTreeNode[] => {
	if (!nodes.length) return [];
	const byId = new Map<string, SubagentNode>();
	for (const n of nodes) byId.set(n.id, n);

	const childrenMap = new Map<string | null, SubagentNode[]>();
	for (const n of nodes) {
		const pid = n.parent_id && byId.has(n.parent_id) ? n.parent_id : null;
		const list = childrenMap.get(pid) ?? [];
		list.push(n);
		childrenMap.set(pid, list);
	}

	const visited = new Set<string>();
	const build = (
		parentId: string | null,
		depth: number,
	): SubagentTreeNode[] => {
		const list = childrenMap.get(parentId) ?? [];
		const out: SubagentTreeNode[] = [];
		for (const node of list) {
			if (visited.has(node.id)) continue;
			visited.add(node.id);
			out.push({
				node,
				depth,
				children: build(node.id, depth + 1),
			});
		}
		return out;
	};

	return build(null, 0);
};

export const flattenSubagentTree = (
	tree: SubagentTreeNode[],
): SubagentTreeNode[] => {
	const out: SubagentTreeNode[] = [];
	const walk = (list: SubagentTreeNode[]) => {
		for (const item of list) {
			out.push(item);
			if (item.children.length) walk(item.children);
		}
	};
	walk(tree);
	return out;
};

const sortSubagentTree = (tree: SubagentTreeNode[]): SubagentTreeNode[] => {
	const latestMs = new Map<string, number>();
	const hasLive = new Map<string, boolean>();
	const compute = (item: SubagentTreeNode): { ts: number; live: boolean } => {
		let ts = subagentActivityMs(item.node);
		let live = LIVE_SUBAGENT_STATUSES.has(item.node.status);
		for (const child of item.children) {
			const c = compute(child);
			if (c.ts > ts) ts = c.ts;
			if (c.live) live = true;
		}
		latestMs.set(item.node.id, ts);
		hasLive.set(item.node.id, live);
		return { ts, live };
	};
	for (const root of tree) compute(root);

	const sortList = (list: SubagentTreeNode[]): SubagentTreeNode[] =>
		[...list]
			.map((item) => ({
				...item,
				children: sortList(item.children),
			}))
			.sort((a, b) => {
				const diff =
					(latestMs.get(b.node.id) ?? 0) - (latestMs.get(a.node.id) ?? 0);
				if (diff !== 0) return diff;
				const aLive = hasLive.get(a.node.id) ? 1 : 0;
				const bLive = hasLive.get(b.node.id) ? 1 : 0;
				return bLive - aLive;
			});

	return sortList(tree);
};

export const partitionSubagents = (
	nodes: SubagentNode[],
	nowMs: number = Date.now(),
): PartitionedSubagents => {
	if (!nodes.length) return { active: [], expired: [] };

	const byId = new Map<string, SubagentNode>();
	for (const n of nodes) byId.set(n.id, n);

	const activeIds = new Set<string>();
	for (const n of nodes) {
		if (!isSubagentActive(n, nowMs)) continue;
		let cur: SubagentNode | undefined = n;
		while (cur && !activeIds.has(cur.id)) {
			activeIds.add(cur.id);
			cur = cur.parent_id ? byId.get(cur.parent_id) : undefined;
		}
	}

	const activeNodes: SubagentNode[] = [];
	const expiredNodes: SubagentNode[] = [];
	for (const n of nodes) {
		if (activeIds.has(n.id)) activeNodes.push(n);
		else expiredNodes.push(n);
	}

	return {
		active: flattenSubagentTree(
			sortSubagentTree(buildSubagentTree(activeNodes)),
		),
		expired: flattenSubagentTree(
			sortSubagentTree(buildSubagentTree(expiredNodes)),
		),
	};
};
