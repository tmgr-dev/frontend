import { roomKey, type ChatMessage, type RoomInfo } from './types';

export function predecessorKey(info: RoomInfo): string | null {
	if (info.room.kind !== 'session') return null;
	const from = info.handoff_from?.trim();
	if (!from || from === info.room.session) return null;
	return roomKey({
		kind: 'session',
		machine: info.room.machine,
		session: from,
	});
}

function roomActivityTs(info: RoomInfo | undefined): number {
	return info?.last?.ts_ms ?? 0;
}

function pickNewestKey(
	keys: readonly string[],
	byKey: ReadonlyMap<string, RoomInfo>,
): string {
	return [...keys].sort((a, b) => {
		const diff = roomActivityTs(byKey.get(b)) - roomActivityTs(byKey.get(a));
		return diff !== 0 ? diff : b.localeCompare(a);
	})[0];
}

function buildHandoffGraph(rooms: readonly RoomInfo[]) {
	const byKey = new Map<string, RoomInfo>();
	for (const r of rooms) {
		if (r.room.kind === 'session') byKey.set(roomKey(r.room), r);
	}
	const predOf = new Map<string, string>();
	const succsOf = new Map<string, string[]>();
	for (const [key, info] of byKey) {
		const pred = predecessorKey(info);
		if (!pred || pred === key || !byKey.has(pred)) continue;
		predOf.set(key, pred);
		const list = succsOf.get(pred) ?? [];
		list.push(key);
		succsOf.set(pred, list);
	}
	return { byKey, predOf, succsOf };
}

export function foldedPredecessorKeys(rooms: readonly RoomInfo[]): Set<string> {
	const { byKey, predOf, succsOf } = buildHandoffGraph(rooms);
	const hidden = new Set<string>();
	const visited = new Set<string>();

	const walkBackFrom = (head: string) => {
		visited.add(head);
		let cur = predOf.get(head);
		while (cur && !visited.has(cur)) {
			visited.add(cur);
			hidden.add(cur);
			cur = predOf.get(cur);
		}
	};

	for (const key of byKey.keys()) {
		if ((succsOf.get(key)?.length ?? 0) === 0) {
			walkBackFrom(key);
		}
	}

	for (const key of byKey.keys()) {
		if (visited.has(key)) continue;
		const component: string[] = [];
		let cur: string | undefined = key;
		while (cur && !visited.has(cur)) {
			visited.add(cur);
			component.push(cur);
			cur = predOf.get(cur);
		}
		if (component.length <= 1) continue;
		const keep = pickNewestKey(component, byKey);
		for (const k of component) {
			if (k !== keep) hidden.add(k);
		}
	}

	return hidden;
}

export function visibleRooms(rooms: readonly RoomInfo[]): RoomInfo[] {
	const hidden = foldedPredecessorKeys(rooms);
	if (hidden.size === 0) return [...rooms];
	return rooms.filter((r) => !hidden.has(roomKey(r.room)));
}

export function resolveLatestSuccessorKey(
	rooms: readonly RoomInfo[],
	key: string,
): string {
	const { byKey, succsOf } = buildHandoffGraph(rooms);
	if (!byKey.has(key)) return key;
	const hidden = foldedPredecessorKeys(rooms);
	if (!hidden.has(key)) return key;
	const seen = new Set<string>([key]);
	const queue: string[] = [key];
	const heads: string[] = [];
	while (queue.length > 0) {
		const cur = queue.shift()!;
		if (!hidden.has(cur)) heads.push(cur);
		for (const s of succsOf.get(cur) ?? []) {
			if (!seen.has(s)) {
				seen.add(s);
				queue.push(s);
			}
		}
	}
	return heads.length > 0
		? pickNewestKey(heads, byKey)
		: pickNewestKey([...seen], byKey);
}

export function handoffChain(
	rooms: readonly RoomInfo[],
	key: string,
): RoomInfo[] {
	const { byKey, predOf } = buildHandoffGraph(rooms);
	const current = byKey.get(key);
	if (!current) return [];
	const chain: RoomInfo[] = [current];
	const seen = new Set<string>([key]);
	let cur = predOf.get(key);
	while (cur && !seen.has(cur)) {
		seen.add(cur);
		const info = byKey.get(cur);
		if (!info) break;
		chain.push(info);
		cur = predOf.get(cur);
	}
	chain.reverse();
	return chain;
}

export function formatHandoffAgentModel(
	info: RoomInfo | undefined,
	fallback: string,
): string {
	const agent = info?.agent?.trim();
	const model = info?.model?.trim();
	if (agent && model) return `${agent} / ${model}`;
	if (agent) return agent;
	if (model) return model;
	return fallback;
}

export function formatHandoffDivider(from: RoomInfo, to: RoomInfo): string {
	return `Handed off from ${formatHandoffAgentModel(from, 'previous agent')} → ${formatHandoffAgentModel(to, 'new agent')}`;
}

export function stitchHandoffTimeline(
	rooms: readonly RoomInfo[],
	messagesByRoom: Readonly<Record<string, ChatMessage[]>>,
	activeKey: string | null,
	reachedStart?: Readonly<Record<string, boolean>>,
): ChatMessage[] {
	if (!activeKey) return [];
	const fullChain = handoffChain(rooms, activeKey);
	if (fullChain.length <= 1) return messagesByRoom[activeKey] ?? [];

	let startIdx = fullChain.length - 1;
	while (startIdx > 0) {
		const curKey = roomKey(fullChain[startIdx].room);
		if (reachedStart && !reachedStart[curKey]) break;
		startIdx -= 1;
	}
	const chain = fullChain.slice(startIdx);
	if (chain.length <= 1) return messagesByRoom[activeKey] ?? [];

	const out: ChatMessage[] = [];
	const seenIds = new Set<string>();
	for (let i = 0; i < chain.length; i++) {
		const seg = chain[i];
		const segKey = roomKey(seg.room);
		const segMsgs = messagesByRoom[segKey] ?? [];
		for (const msg of segMsgs) {
			if (seenIds.has(msg.id)) continue;
			seenIds.add(msg.id);
			out.push(msg);
		}
		if (i < chain.length - 1) {
			const next = chain[i + 1];
			const nextKey = roomKey(next.room);
			const nextMsgs = messagesByRoom[nextKey] ?? [];
			const dividerId = `handoff:${segKey}->${nextKey}`;
			const ts =
				nextMsgs[0]?.ts_ms ??
				segMsgs[segMsgs.length - 1]?.ts_ms ??
				next.last?.ts_ms ??
				seg.last?.ts_ms ??
				0;
			out.push({
				v: 1,
				id: dividerId,
				room: next.room,
				author: { kind: 'system', id: 'handoff' },
				ts_ms: ts,
				kind: 'system',
				body_md: formatHandoffDivider(seg, next),
			});
		}
	}
	return out;
}
