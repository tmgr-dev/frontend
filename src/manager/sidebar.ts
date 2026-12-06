import { infoTitle, type Translate } from './sessionTitle';
import { roomKey, type RoomInfo } from './types';

export interface StateCounts {
	working: number;
	waiting: number;
	failed: number;
}

export interface NeedsYouRow {
	key: string;
	tag: 'permission' | 'question' | 'failed';
	title: string;
}

const sessionsOf = (rooms: RoomInfo[]): RoomInfo[] =>
	rooms.filter((r) => r.room.kind !== 'manager');

export const rowTitle = (
	info: RoomInfo,
	machineLabel?: string,
	t?: Translate,
): string =>
	info.task && info.agent
		? `${info.agent} · ${info.task}`
		: infoTitle(info, machineLabel, t).text;

export const stateCounts = (rooms: RoomInfo[]): StateCounts => {
	const counts: StateCounts = { working: 0, waiting: 0, failed: 0 };
	for (const r of sessionsOf(rooms)) {
		if (r.state === 'working' || r.state === 'failed') counts[r.state] += 1;
		else if (
			r.state === 'waiting' ||
			r.state === 'blocked' ||
			r.state === 'asking'
		)
			counts.waiting += 1;
	}
	return counts;
};

const NEED_TAG: Record<string, NeedsYouRow['tag']> = {
	blocked: 'permission',
	asking: 'question',
	failed: 'failed',
};
const NEED_ORDER: NeedsYouRow['tag'][] = ['permission', 'question', 'failed'];

export const needsYou = (
	rooms: RoomInfo[],
	machineLabel?: (info: RoomInfo) => string | undefined,
	t?: Translate,
): NeedsYouRow[] => {
	const rows: NeedsYouRow[] = [];
	for (const r of sessionsOf(rooms)) {
		const tag = r.state ? NEED_TAG[r.state] : undefined;
		if (tag)
			rows.push({
				key: roomKey(r.room),
				tag,
				title: rowTitle(r, machineLabel?.(r), t),
			});
	}
	return rows.sort(
		(a, b) => NEED_ORDER.indexOf(a.tag) - NEED_ORDER.indexOf(b.tag),
	);
};
