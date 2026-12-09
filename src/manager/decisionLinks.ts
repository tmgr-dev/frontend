import { roomKey, type RoomInfo } from './types';

export const localSessionRoomKey = (
	rooms: RoomInfo[],
	session: string,
): string | null => {
	const machine = rooms.find(
		(r) => r.room.kind === 'manager' && r.local === true,
	)?.room.machine;
	if (!machine) return null;
	const found = rooms.find(
		(r) =>
			r.room.kind === 'session' &&
			r.local === true &&
			r.room.machine === machine &&
			r.room.session === session,
	);
	return found ? roomKey(found.room) : null;
};

export const localSessionOf = (info: RoomInfo | undefined): string | null =>
	info && info.local === true && info.room.kind === 'session'
		? (info.room.session ?? null)
		: null;
