import { dayKey } from './components/viewHelpers';
import { roomKey, type ChatMessage, type RoomRef } from './types';

export type DayKind = 'today' | 'yesterday' | 'earlier';

export interface HitGroup {
	roomKey: string;
	room: RoomRef;
	hits: ChatMessage[];
	newestTs: number;
}

export interface DaySection {
	key: DayKind;
	kind: DayKind;
	groups: HitGroup[];
}

const dayKindOf = (tsMs: number, now: number): DayKind => {
	const yesterday = new Date(now);
	yesterday.setDate(yesterday.getDate() - 1);
	if (dayKey(tsMs) === dayKey(now)) return 'today';
	if (dayKey(tsMs) === dayKey(yesterday.getTime())) return 'yesterday';
	return 'earlier';
};

export const groupHits = (hits: ChatMessage[], now: number): DaySection[] => {
	const byRoom = new Map<string, HitGroup>();
	for (const hit of hits) {
		const key = roomKey(hit.room);
		const group = byRoom.get(key);
		if (group) {
			group.hits.push(hit);
			group.newestTs = Math.max(group.newestTs, hit.ts_ms);
		} else {
			byRoom.set(key, {
				roomKey: key,
				room: hit.room,
				hits: [hit],
				newestTs: hit.ts_ms,
			});
		}
	}

	const groups = [...byRoom.values()].sort((a, b) => b.newestTs - a.newestTs);
	const sections: DaySection[] = [];
	for (const group of groups) {
		const kind = dayKindOf(group.newestTs, now);
		let section = sections.find((s) => s.kind === kind);
		if (!section) {
			section = { key: kind, kind, groups: [] };
			sections.push(section);
		}
		section.groups.push(group);
	}
	return sections;
};
