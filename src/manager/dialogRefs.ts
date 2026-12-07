import type {
	ChatMessage,
	DialogRef,
	InteractiveDialog,
	RoomInfo,
} from './types';

const SESSION_RE = /^[A-Za-z0-9._-]{1,64}$/;
const DIALOG_ID_RE = /^[0-9a-f]{16}$/;

export const dialogRefOf = (m: ChatMessage): DialogRef | undefined => {
	if (m.author.kind !== 'manager' || m.room.kind !== 'manager')
		return undefined;
	const ref: unknown = m.dialog_ref;
	if (!ref || typeof ref !== 'object') return undefined;
	const { session, dialog_id } = ref as Record<string, unknown>;
	if (typeof session !== 'string' || !SESSION_RE.test(session))
		return undefined;
	if (typeof dialog_id !== 'string' || !DIALOG_ID_RE.test(dialog_id)) {
		return undefined;
	}
	return { session, dialog_id };
};

export interface LiveDialog {
	room: RoomInfo;
	dialog: InteractiveDialog;
}

export const liveDialogFor = (
	m: ChatMessage,
	ref: DialogRef,
	rooms: RoomInfo[],
): LiveDialog | null => {
	const room = rooms.find(
		(r) =>
			r.room.kind === 'session' &&
			r.room.machine === m.room.machine &&
			r.room.session === ref.session,
	);
	const dialog = room?.active_dialog;
	if (!room || !dialog || dialog.dialog_id !== ref.dialog_id) return null;
	return { room, dialog };
};
