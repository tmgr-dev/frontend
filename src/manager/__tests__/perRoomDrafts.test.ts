import { attachFilesToStore, type PreparedAttachment } from '../clipboard';
import { createManagerStore, type ManagerApi } from '../store';
import {
	roomKey,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
	type SendParams,
} from '../types';

const ROOM_A: RoomRef = { kind: 'manager', machine: 'mac' };
const ROOM_B: RoomRef = { kind: 'session', machine: 'mac', session: 's1' };
const ROOM_C: RoomRef = { kind: 'session', machine: 'mac', session: 's2' };
const KEY_A = roomKey(ROOM_A);
const KEY_B = roomKey(ROOM_B);
const KEY_C = roomKey(ROOM_C);
const BLOB_CAPS = ['chat.v1', 'chat.blob.v1'];

const sentRow = (p: SendParams): ChatMessage => ({
	v: 1,
	id: p.id ?? 'm1',
	room: p.room,
	author: { kind: 'owner', id: 'owner' },
	ts_ms: p.ts_ms ?? 1,
	kind: 'text',
	body_md: p.body_md,
	attachments: p.attachments,
});

const setup = (
	initialRooms: RoomInfo[] = [
		{ room: ROOM_A, title: 'Manager' },
		{ room: ROOM_B, title: 'Session 1' },
	],
) => {
	let currentRooms = [...initialRooms];
	const putBlob = jest.fn(async () => undefined);
	const send = jest.fn(async (p: SendParams) => sentRow(p));
	const api: ManagerApi = {
		rooms: jest.fn(async () => currentRooms),
		history: jest.fn(async () => []),
		send,
		commands: jest.fn(async () => []),
		search: jest.fn(async () => []),
		queued: jest.fn(async () => []),
		cancel: jest.fn(async () => true),
		agentModels: jest.fn(async () => []),
		audit: jest.fn(async () => []),
		spawn: jest.fn(async () => undefined),
		switchAgent: jest.fn(async () => ({ new_session: { id: 's2' } })),
		stop: jest.fn(async () => ({ exited: true })),
		remove: jest.fn(async () => undefined),
		onMessage: jest.fn(async () => () => {}),
		onActivity: jest.fn(async () => () => {}),
		caps: jest.fn(async () => BLOB_CAPS),
		putBlob,
	};
	const store = createManagerStore(api);
	return {
		store,
		api,
		putBlob,
		send,
		setRooms(next: RoomInfo[]) {
			currentRooms = next;
		},
	};
};

const textFile = (name: string, sha = `sha-${name}`) => ({
	name,
	type: 'text/plain',
	size: 4,
	sha256: sha,
	blob: new Blob([new Uint8Array([1, 2, 3, 4])], { type: 'text/plain' }),
});

const imageFile = (name: string, sha = `sha-${name}`) => ({
	name,
	type: 'image/png',
	size: 8,
	sha256: sha,
	blob: new Blob([new Uint8Array(8)], { type: 'image/png' }),
	previewable: true,
});

describe('per-room composer drafts', () => {
	let createSpy: jest.Mock;
	let revokeSpy: jest.Mock;
	let origCreate: typeof URL.createObjectURL | undefined;
	let origRevoke: typeof URL.revokeObjectURL | undefined;
	let seq = 0;

	beforeEach(() => {
		seq = 0;
		origCreate = URL.createObjectURL;
		origRevoke = URL.revokeObjectURL;
		createSpy = jest.fn(() => `blob:preview-${++seq}`);
		revokeSpy = jest.fn();
		Object.defineProperty(URL, 'createObjectURL', {
			configurable: true,
			writable: true,
			value: createSpy,
		});
		Object.defineProperty(URL, 'revokeObjectURL', {
			configurable: true,
			writable: true,
			value: revokeSpy,
		});
	});

	afterEach(() => {
		Object.defineProperty(URL, 'createObjectURL', {
			configurable: true,
			writable: true,
			value: origCreate,
		});
		Object.defineProperty(URL, 'revokeObjectURL', {
			configurable: true,
			writable: true,
			value: origRevoke,
		});
	});

	it('isolates draft text per room and restores exact text on switch back', async () => {
		const { store } = setup();
		await store.init();
		await store.select(KEY_A);

		store.draft.text = 'draft for room A';
		await store.select(KEY_B);
		expect(store.draft.text).toBe('');

		store.draft.text = 'draft for room B';
		await store.select(KEY_A);
		expect(store.draft.text).toBe('draft for room A');

		await store.select(KEY_B);
		expect(store.draft.text).toBe('draft for room B');
	});

	it('preserves attachments, preview URLs, and held Files across room switches and uploads cleanly on send', async () => {
		const { store, putBlob, send } = setup();
		await store.init();
		await store.select(KEY_A);

		store.draft.text = 'see attached';
		store.addAttachment(textFile('notes.txt'));
		store.addAttachment(imageFile('shot.png'));
		expect(store.draft.attachments).toHaveLength(2);
		expect(store.attachmentPreviews['sha-shot.png']).toBe('blob:preview-1');

		await store.select(KEY_B);
		expect(store.draft.text).toBe('');
		expect(store.draft.attachments).toEqual([]);
		expect(revokeSpy).not.toHaveBeenCalled();
		expect(store.attachmentPreviews['sha-shot.png']).toBe('blob:preview-1');

		await store.select(KEY_A);
		expect(store.draft.text).toBe('see attached');
		expect(store.draft.attachments.map((a) => a.name)).toEqual([
			'notes.txt',
			'shot.png',
		]);
		expect(store.attachmentPreviews['sha-shot.png']).toBe('blob:preview-1');

		await store.send();
		expect(putBlob).toHaveBeenCalledWith(
			ROOM_A,
			'sha-notes.txt',
			expect.any(Uint8Array),
		);
		expect(putBlob).toHaveBeenCalledWith(
			ROOM_A,
			'sha-shot.png',
			expect.any(Uint8Array),
		);
		expect(send).toHaveBeenCalledTimes(1);
		expect(store.draft.text).toBe('');
		expect(store.draft.attachments).toEqual([]);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(store.attachmentPreviews['sha-shot.png']).toBeUndefined();
	});

	it('does not wipe draft, attachments, reply, or bump draftEpoch when re-selecting the active room', async () => {
		const { store } = setup();
		await store.init();
		await store.select(KEY_A);

		store.draft.text = 'still typing';
		store.addAttachment(imageFile('shot.png'));
		store.setReply({
			v: 1,
			id: 'm1',
			room: ROOM_A,
			author: { kind: 'manager', id: 'mgr' },
			ts_ms: 1,
			kind: 'text',
			body_md: 'hello',
		});
		const epochBefore = store.draftEpoch;

		await store.select(KEY_A);
		expect(store.draft.text).toBe('still typing');
		expect(store.draft.attachments.map((a) => a.name)).toEqual(['shot.png']);
		expect(store.replyTo?.id).toBe('m1');
		expect(store.draftEpoch).toBe(epochBefore);
		expect(revokeSpy).not.toHaveBeenCalled();
	});

	it('prunes and revokes only unused attachments when sending or removing in one room while preserving another room', async () => {
		const { store, putBlob } = setup();
		await store.init();
		await store.select(KEY_A);

		store.addAttachment(imageFile('only-a.png'));
		store.addAttachment(imageFile('shared.png', 'sha-shared'));

		await store.select(KEY_B);
		store.addAttachment(imageFile('only-b.png'));
		store.addAttachment(imageFile('shared.png', 'sha-shared'));
		expect(createSpy).toHaveBeenCalledTimes(3);

		await store.select(KEY_A);
		store.removeAttachment(0);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(store.attachmentPreviews['sha-only-a.png']).toBeUndefined();
		expect(store.attachmentPreviews['sha-shared']).toBe('blob:preview-2');
		expect(store.attachmentPreviews['sha-only-b.png']).toBe('blob:preview-3');

		store.draft.text = 'send shared from A';
		await store.send();
		expect(revokeSpy).not.toHaveBeenCalledWith('blob:preview-2');
		expect(store.attachmentPreviews['sha-shared']).toBe('blob:preview-2');
		expect(store.attachmentPreviews['sha-only-b.png']).toBe('blob:preview-3');

		await store.select(KEY_B);
		expect(store.draft.attachments.map((a) => a.sha256)).toEqual([
			'sha-only-b.png',
			'sha-shared',
		]);
		store.draft.text = 'send both from B';
		await store.send();
		expect(putBlob).toHaveBeenCalledWith(
			ROOM_B,
			'sha-only-b.png',
			expect.any(Uint8Array),
		);
		expect(putBlob).toHaveBeenCalledWith(
			ROOM_B,
			'sha-shared',
			expect.any(Uint8Array),
		);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-2');
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-3');
		expect(store.attachmentPreviews).toEqual({});
	});

	it('drops async attachment preparation if user switches rooms before staging finishes', async () => {
		const { store } = setup();
		await store.init();
		await store.select(KEY_A);

		let resolvePrepare!: (res: PreparedAttachment) => void;
		const prepare = jest.fn(
			() =>
				new Promise<PreparedAttachment>((res) => {
					resolvePrepare = res;
				}),
		);
		const file = new File([new Uint8Array([1, 2, 3])], 'late.png', {
			type: 'image/png',
		});
		const task = attachFilesToStore(store, [file], true, prepare);
		await store.select(KEY_B);
		resolvePrepare({
			ok: true,
			file: imageFile('late.png'),
		});
		await task;

		expect(store.draft.attachments).toEqual([]);
		await store.select(KEY_A);
		expect(store.draft.attachments).toEqual([]);
	});

	it('migrates a saved draft across handoff successor resolution', async () => {
		const t = setup([
			{ room: ROOM_A, title: 'Manager' },
			{ room: ROOM_B, title: 'Session 1' },
		]);
		await t.store.init();
		await t.store.select(KEY_B);
		t.store.draft.text = 'handoff draft';
		t.store.addAttachment(imageFile('handoff.png'));

		await t.store.select(KEY_A);
		t.setRooms([
			{ room: ROOM_A, title: 'Manager' },
			{ room: ROOM_B, title: 'Session 1' },
			{ room: ROOM_C, title: 'Session 2', handoff_from: 's1' },
		]);
		await t.store.loadRooms();

		await t.store.select(KEY_B);
		expect(t.store.activeKey).toBe(KEY_C);
		expect(t.store.draft.text).toBe('handoff draft');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual([
			'handoff.png',
		]);
		expect(t.store.attachmentPreviews['sha-handoff.png']).toBe(
			'blob:preview-1',
		);
	});

	it('cleans up saved draft previews when a room disappears from loadRooms', async () => {
		const t = setup([
			{ room: ROOM_A, title: 'Manager' },
			{ room: ROOM_B, title: 'Session 1' },
		]);
		await t.store.init();
		await t.store.select(KEY_B);
		t.store.draft.text = 'gone soon';
		t.store.addAttachment(imageFile('gone.png'));

		await t.store.select(KEY_A);
		expect(t.store.attachmentPreviews['sha-gone.png']).toBe('blob:preview-1');

		t.setRooms([{ room: ROOM_A, title: 'Manager' }]);
		await t.store.loadRooms();
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews).toEqual({});
	});

	it('clears matching saved draft of room A without disturbing room B when switching during pre-send caps check', async () => {
		let resolveCaps!: (caps: string[]) => void;
		let deferCaps = false;
		const t = setup();
		t.api.caps = jest.fn(() => {
			if (!deferCaps) return Promise.resolve(BLOB_CAPS);
			return new Promise<string[]>((res) => {
				resolveCaps = res;
			});
		});
		await t.store.init();
		await t.store.select(KEY_A);
		t.store.draft.text = 'from A';
		t.store.addAttachment(imageFile('a.png'));

		deferCaps = true;
		const sending = t.store.send();
		await t.store.select(KEY_B);
		t.store.draft.text = 'composing in B';
		t.store.addAttachment(imageFile('b.png'));

		resolveCaps(BLOB_CAPS);
		await sending;

		expect(t.store.activeKey).toBe(KEY_B);
		expect(t.store.draft.text).toBe('composing in B');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual(['b.png']);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews['sha-a.png']).toBeUndefined();
		expect(t.store.attachmentPreviews['sha-b.png']).toBe('blob:preview-2');

		await t.store.select(KEY_A);
		expect(t.store.draft.text).toBe('');
		expect(t.store.draft.attachments).toEqual([]);
	});

	it('preserves room A saved draft if upload fails after switching to room B during pre-send caps check', async () => {
		let resolveCaps!: (caps: string[]) => void;
		let deferCaps = false;
		const t = setup();
		t.api.caps = jest.fn(() => {
			if (!deferCaps) return Promise.resolve(BLOB_CAPS);
			return new Promise<string[]>((res) => {
				resolveCaps = res;
			});
		});
		t.putBlob.mockRejectedValueOnce(new Error('network lost'));
		await t.store.init();
		await t.store.select(KEY_A);
		t.store.draft.text = 'from A';
		t.store.addAttachment(imageFile('a.png'));

		deferCaps = true;
		const sending = t.store.send();
		await t.store.select(KEY_B);
		t.store.draft.text = 'composing in B';

		resolveCaps(BLOB_CAPS);
		await sending;

		expect(t.store.activeKey).toBe(KEY_B);
		expect(t.store.draft.text).toBe('composing in B');
		expect(revokeSpy).not.toHaveBeenCalled();

		await t.store.select(KEY_A);
		expect(t.store.draft.text).toBe('from A');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual(['a.png']);
		expect(t.store.attachmentPreviews['sha-a.png']).toBe('blob:preview-1');
	});

	it('does not delete a newer saved draft in room A on ABA revisit during pre-send caps check', async () => {
		let resolveCaps!: (caps: string[]) => void;
		let deferCaps = false;
		const t = setup();
		t.api.caps = jest.fn(() => {
			if (!deferCaps) return Promise.resolve(BLOB_CAPS);
			return new Promise<string[]>((res) => {
				resolveCaps = res;
			});
		});
		await t.store.init();
		await t.store.select(KEY_A);
		t.store.draft.text = 'same text';
		t.store.addAttachment(imageFile('a.png'));

		deferCaps = true;
		const sending = t.store.send();
		await t.store.select(KEY_B);
		await t.store.select(KEY_A);
		await t.store.select(KEY_B);

		resolveCaps(BLOB_CAPS);
		await sending;

		await t.store.select(KEY_A);
		expect(t.store.draft.text).toBe('same text');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual(['a.png']);
		expect(t.store.attachmentPreviews['sha-a.png']).toBe('blob:preview-1');
	});

	it('does not delete a draft edited away and back to the same text during pre-send caps check', async () => {
		let resolveCaps!: (caps: string[]) => void;
		let deferCaps = false;
		const t = setup();
		t.api.caps = jest.fn(() => {
			if (!deferCaps) return Promise.resolve(BLOB_CAPS);
			return new Promise<string[]>((res) => {
				resolveCaps = res;
			});
		});
		await t.store.init();
		await t.store.select(KEY_A);
		t.store.draft.text = 'same text';
		t.store.addAttachment(imageFile('a.png'));

		deferCaps = true;
		const sending = t.store.send();
		t.store.draft.text = 'changed';
		t.store.draft.text = 'same text';
		await t.store.select(KEY_B);

		resolveCaps(BLOB_CAPS);
		await sending;

		await t.store.select(KEY_A);
		expect(t.store.draft.text).toBe('same text');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual(['a.png']);
		expect(t.store.attachmentPreviews['sha-a.png']).toBe('blob:preview-1');
	});

	it('clears a saved draft migrated to a handoff successor when the original send completes', async () => {
		let resolveCaps!: (caps: string[]) => void;
		let deferCaps = false;
		const t = setup([
			{ room: ROOM_A, title: 'Manager' },
			{ room: ROOM_B, title: 'Session 1' },
		]);
		t.api.caps = jest.fn(() => {
			if (!deferCaps) return Promise.resolve(BLOB_CAPS);
			return new Promise<string[]>((res) => {
				resolveCaps = res;
			});
		});
		await t.store.init();
		await t.store.select(KEY_B);
		t.store.draft.text = 'send before handoff';
		t.store.addAttachment(imageFile('handoff-send.png'));

		deferCaps = true;
		const sending = t.store.send();
		await t.store.select(KEY_A);
		t.setRooms([
			{ room: ROOM_A, title: 'Manager' },
			{ room: ROOM_B, title: 'Session 1' },
			{ room: ROOM_C, title: 'Session 2', handoff_from: 's1' },
		]);
		await t.store.loadRooms();

		resolveCaps(BLOB_CAPS);
		await sending;

		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews).toEqual({});
		await t.store.select(KEY_C);
		expect(t.store.draft.text).toBe('');
		expect(t.store.draft.attachments).toEqual([]);
	});
});
