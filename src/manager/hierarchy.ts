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

export const HANDOFF_TOKENS = 180_000;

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
