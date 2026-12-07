import { dialogRefOf, liveDialogFor } from '../dialogRefs';
import type { ChatMessage, RoomInfo } from '../types';

const managerRoom = { kind: 'manager', machine: 'mx' } as const;

const msg = (dialog_ref?: unknown): ChatMessage =>
	({
		v: 1,
		id: 'm_1',
		room: managerRoom,
		author: { kind: 'manager', id: 'm' },
		ts_ms: 1,
		kind: 'text',
		body_md: 'Prompt waiting in s1',
		dialog_ref,
	}) as ChatMessage;

const sessionRoom = (
	session: string,
	dialogId?: string,
	machine = 'mx',
): RoomInfo =>
	({
		room: { kind: 'session', machine, session },
		title: session,
		active_dialog: dialogId
			? {
					dialog_id: dialogId,
					title: 't',
					question: 'q',
					options: [{ index: 0, key: '1', label: 'Yes' }],
				}
			: undefined,
	}) as RoomInfo;

const ID = '0123456789abcdef';

describe('dialogRefOf', () => {
	it('accepts a well formed ref', () => {
		expect(dialogRefOf(msg({ session: 's1', dialog_id: ID }))).toEqual({
			session: 's1',
			dialog_id: ID,
		});
	});

	it.each([
		undefined,
		null,
		'x',
		{},
		{ session: 's1' },
		{ session: 's1', dialog_id: 'ABCDEF0123456789' },
		{ session: 's1', dialog_id: '0123456789abcde' },
		{ session: 's/1', dialog_id: ID },
		{ session: '', dialog_id: ID },
		{ session: 'a'.repeat(65), dialog_id: ID },
		{ session: 5, dialog_id: ID },
	])('treats %j as absent', (ref) => {
		expect(dialogRefOf(msg(ref))).toBeUndefined();
	});

	it('ignores a ref on a message the manager did not author', () => {
		const m = msg({ session: 's1', dialog_id: ID });
		expect(
			dialogRefOf({ ...m, author: { kind: 'owner', id: 'o' } } as ChatMessage),
		).toBeUndefined();
	});

	it('ignores a ref outside the manager room', () => {
		const m = msg({ session: 's1', dialog_id: ID });
		expect(
			dialogRefOf({
				...m,
				room: { kind: 'session', machine: 'mx', session: 's1' },
			} as ChatMessage),
		).toBeUndefined();
	});
});

describe('liveDialogFor', () => {
	const ref = { session: 's1', dialog_id: ID };

	it('finds the matching session room with the same dialog id', () => {
		const rooms = [sessionRoom('s2', ID), sessionRoom('s1', ID)];
		expect(liveDialogFor(msg(ref), ref, rooms)?.room.room.session).toBe('s1');
	});

	it('is null when the dialog id changed', () => {
		expect(
			liveDialogFor(msg(ref), ref, [sessionRoom('s1', 'ffffffffffffffff')]),
		).toBeNull();
	});

	it('is null when the dialog is gone', () => {
		expect(liveDialogFor(msg(ref), ref, [sessionRoom('s1')])).toBeNull();
	});

	it('does not match a session on another machine', () => {
		expect(
			liveDialogFor(msg(ref), ref, [sessionRoom('s1', ID, 'other')]),
		).toBeNull();
	});
});
