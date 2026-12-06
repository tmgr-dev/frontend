import type { RoomInfo } from './types';

export const isClosed = (info: RoomInfo): boolean =>
	info.room.kind === 'session' && info.state === 'exited';

export const splitClosed = (
	rooms: RoomInfo[],
): { live: RoomInfo[]; closed: RoomInfo[] } => ({
	live: rooms.filter((r) => !isClosed(r)),
	closed: rooms.filter(isClosed),
});
