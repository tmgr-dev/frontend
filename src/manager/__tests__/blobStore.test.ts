import { createManagerStore, type ManagerApi } from '../store';
import {
	roomKey,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
	type SendParams,
} from '../types';

const MGR: RoomRef = { kind: 'manager', machine: 'mac' };
const FAR: RoomRef = { kind: 'session', machine: 'far', session: 's9' };
const BLOB_CAPS = ['chat.v1', 'chat.blob.v1'];
const RUNNER_OFF_TEXT =
	'Sending files needs the agent runner: turn it on in Settings → Agent runner and make sure it is running';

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
	caps: string[] = BLOB_CAPS,
	over: Partial<ManagerApi> = {},
	rooms: RoomInfo[] = [
		{ room: MGR, title: 'Manager' },
		{ room: FAR, title: 'Far', local: false },
	],
) => {
	const calls: string[] = [];
	const putBlob = jest.fn(
		async (_room: RoomRef, sha: string, _bytes: Uint8Array) => {
			calls.push(`put:${sha}`);
		},
	);
	const send = jest.fn(async (p: SendParams) => {
		calls.push('send');
		return sentRow(p);
	});
	const api: ManagerApi = {
		rooms: jest.fn(async () => rooms),
		history: jest.fn(async () => []),
		send,
		commands: jest.fn(async () => []),
		search: jest.fn(async () => []),
		queued: jest.fn(async () => []),
		cancel: jest.fn(async () => true),
		agentModels: jest.fn(async () => {
			throw new Error('none');
		}),
		audit: jest.fn(async () => []),
		spawn: jest.fn(async () => undefined),
		switchAgent: jest.fn(async () => ({ new_session: { id: 's2' } })),
		stop: jest.fn(async () => ({ exited: true })),
		remove: jest.fn(async () => undefined),
		onMessage: jest.fn(async () => () => {}),
		onActivity: jest.fn(async () => () => {}),
		caps: jest.fn(async () => caps),
		putBlob,
		...over,
	};
	return { store: createManagerStore(api), api, calls, putBlob, send };
};

const file = (name: string, bytes = 3) => ({
	name,
	type: 'text/plain',
	size: bytes,
	sha256: `sha-${name}`,
	blob: new Blob([new Uint8Array(bytes)]),
});

const ready = async (
	t: ReturnType<typeof setup>,
	key = roomKey(MGR),
	text = 'look',
) => {
	await t.store.init();
	await t.store.select(key);
	t.store.draft.text = text;
};

describe('attachment bytes', () => {
	it('puts every file before the message is sent, in order', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(file('a'));
		t.store.addAttachment(file('b'));
		await t.store.send();
		expect(t.calls).toEqual(['put:sha-a', 'put:sha-b', 'send']);
		expect(t.putBlob.mock.calls[0][0]).toEqual(MGR);
		const bytes = t.putBlob.mock.calls[0][2] as Uint8Array;
		expect(bytes).toBeInstanceOf(Uint8Array);
		expect(bytes.length).toBe(3);
		expect(t.send.mock.calls[0][0].attachments?.map((a) => a.sha256)).toEqual([
			'sha-a',
			'sha-b',
		]);
		expect(t.store.draft.attachments).toEqual([]);
	});

	it('uploads a file that is attached twice once', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(file('a'));
		t.store.addAttachment(file('a'));
		await t.store.send();
		expect(t.calls).toEqual(['put:sha-a', 'send']);
	});

	it('sends a file of exactly 25 MiB and refuses one byte more', async () => {
		const t = setup();
		await ready(t);
		const limit = 25 * 1024 * 1024;
		t.store.addAttachment({ ...file('edge'), size: limit });
		expect(t.store.draft.attachments).toHaveLength(1);
		t.store.addAttachment({ ...file('big'), size: limit + 1 });
		expect(t.store.draft.attachments).toHaveLength(1);
		expect(t.store.error).toMatch(/25 MiB/);
	});

	it('refuses an empty file', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment({ ...file('none', 0) });
		expect(t.store.draft.attachments).toEqual([]);
		expect(t.store.error).toBe('none is empty');
	});

	it('stops at the first failed put, sends nothing and keeps the draft', async () => {
		const putBlob = jest.fn(async (_r: RoomRef, sha: string) => {
			if (sha === 'sha-b') throw new Error('disk full');
		});
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t);
		t.store.addAttachment(file('a'));
		t.store.addAttachment(file('b'));
		t.store.addAttachment(file('c'));
		await t.store.send();
		expect(putBlob).toHaveBeenCalledTimes(2);
		expect(t.send).not.toHaveBeenCalled();
		expect(t.store.error).toBe('disk full');
		expect(t.store.draft.text).toBe('look');
		expect(t.store.draft.attachments.map((a) => a.name)).toEqual([
			'a',
			'b',
			'c',
		]);
	});

	it('uploads again from the kept draft on the next try', async () => {
		let fail = true;
		const putBlob = jest.fn(async () => {
			if (fail) throw new Error('busy');
		});
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t);
		t.store.addAttachment(file('a'));
		await t.store.send();
		fail = false;
		await t.store.send();
		expect(t.send).toHaveBeenCalledTimes(1);
		expect(putBlob).toHaveBeenCalledTimes(2);
	});

	it('keeps the bytes of a removed attachment out of the next send', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(file('a'));
		t.store.removeAttachment(0);
		t.store.addAttachment(file('b'));
		await t.store.send();
		expect(t.calls).toEqual(['put:sha-b', 'send']);
	});

	it('sends metadata without a put when the bytes are not held', async () => {
		const t = setup([]);
		await ready(t);
		const { blob: _blob, ...bare } = file('a');
		t.store.addAttachment(bare);
		await t.store.send();
		expect(t.calls).toEqual(['send']);
	});
});

describe('attachment gates', () => {
	it('sends files to a room on another machine without the local blob capability', async () => {
		const t = setup(['chat.v1']);
		await ready(t, roomKey(FAR));
		t.store.addAttachment(file('a'));
		t.store.addAttachment(file('b'));
		await t.store.send();
		expect(t.calls).toEqual(['put:sha-a', 'put:sha-b', 'send']);
		expect(t.putBlob.mock.calls[0][0]).toEqual(FAR);
		expect(t.send.mock.calls[0][0].attachments?.map((a) => a.sha256)).toEqual([
			'sha-a',
			'sha-b',
		]);
		expect(t.store.error).toBeNull();
		expect(t.store.draft.attachments).toEqual([]);
	});

	it('sends only files to another machine', async () => {
		const t = setup();
		await ready(t, roomKey(FAR), '');
		t.store.addAttachment(file('a'));
		await t.store.send();
		expect(t.calls).toEqual(['put:sha-a', 'send']);
		expect(t.send.mock.calls[0][0].body_md).toBe('');
	});

	it('accepts 6 MiB for another machine and refuses one byte more with a clear error', async () => {
		const t = setup();
		await ready(t, roomKey(FAR));
		const limit = 6 * 1024 * 1024;
		t.store.addAttachment({ ...file('edge'), size: limit });
		expect(t.store.draft.attachments).toHaveLength(1);
		t.store.addAttachment({ ...file('big'), size: limit + 1 });
		expect(t.store.draft.attachments).toHaveLength(1);
		expect(t.store.error).toBe(
			'big is larger than 6 MiB, the limit for another machine',
		);
	});

	it('refuses more than 25 MiB in total for another machine', async () => {
		const t = setup();
		await ready(t, roomKey(FAR));
		const limit = 6 * 1024 * 1024;
		for (const n of ['a', 'b', 'c', 'd']) {
			t.store.addAttachment({ ...file(n), size: limit });
		}
		expect(t.store.draft.attachments).toHaveLength(4);
		t.store.addAttachment({ ...file('e'), size: 2 * 1024 * 1024 });
		expect(t.store.draft.attachments).toHaveLength(4);
		expect(t.store.error).toBe(
			'Files for another machine can be at most 25 MiB in total',
		);
	});

	it('still allows a large file to a room on this machine', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment({ ...file('big'), size: 20 * 1024 * 1024 });
		expect(t.store.draft.attachments).toHaveLength(1);
	});

	it('rechecks the limit when the room changed after the file was added', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment({ ...file('big'), size: 7 * 1024 * 1024 });
		t.store.activeKey = roomKey(FAR);
		await t.store.send();
		expect(t.store.error).toBe(
			'big is larger than 6 MiB, the limit for another machine',
		);
		expect(t.putBlob).not.toHaveBeenCalled();
		expect(t.send).not.toHaveBeenCalled();
		expect(t.store.draft.text).toBe('look');
		expect(t.store.draft.attachments).toHaveLength(1);
		expect(t.store.messagesByRoom[roomKey(FAR)] ?? []).toEqual([]);
	});

	it('keeps the draft and shows the reason when the other machine refuses the file', async () => {
		const putBlob = jest.fn(async () => {
			throw new Error('Update tmgr on that machine to receive files');
		});
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t, roomKey(FAR));
		t.store.addAttachment(file('a'));
		await t.store.send();
		expect(t.store.error).toBe('Update tmgr on that machine to receive files');
		expect(t.send).not.toHaveBeenCalled();
		expect(t.store.draft.text).toBe('look');
		expect(t.store.draft.attachments).toHaveLength(1);
	});

	it('refuses a local room whose runner has no blob capability', async () => {
		const t = setup(['chat.v1']);
		await ready(t);
		t.store.addAttachment(file('a'));
		await t.store.send();
		expect(t.store.error).toBe('Update tmgr on this machine to send files');
		expect(t.putBlob).not.toHaveBeenCalled();
		expect(t.send).not.toHaveBeenCalled();
		expect(t.store.draft.attachments).toHaveLength(1);
	});

	it.each(['disabled', 'absent'])(
		'still sends files to a remote room when the local runner is %s',
		async (state) => {
			const t = setup(BLOB_CAPS, {
				status: jest.fn(async () => ({ state, caps: [] })),
				caps: undefined,
			});
			await ready(t, roomKey(FAR));
			t.store.addAttachment(file('a'));
			await t.store.send();
			expect(t.store.error).toBeNull();
			expect(t.calls).toEqual(['put:sha-a', 'send']);
		},
	);

	it.each(['disabled', 'absent'])(
		'blames the %s runner when sending files to a local room',
		async (state) => {
			const t = setup(BLOB_CAPS, {
				status: jest.fn(async () => ({ state, caps: [] })),
				caps: undefined,
			});
			await ready(t);
			t.store.addAttachment(file('a'));
			await t.store.send();
			expect(t.store.error).toBe(RUNNER_OFF_TEXT);
			expect(t.putBlob).not.toHaveBeenCalled();
			expect(t.send).not.toHaveBeenCalled();
			expect(t.store.draft.text).toBe('look');
			expect(t.store.draft.attachments).toHaveLength(1);
		},
	);

	it('rechecks the runner when sending files, so turning it on takes effect without a resync', async () => {
		let state = 'disabled';
		const status = jest.fn(async () => ({
			state,
			caps: state === 'ready' ? BLOB_CAPS : [],
		}));
		const t = setup(BLOB_CAPS, { status, caps: undefined });
		await ready(t);
		t.store.addAttachment(file('a'));
		await t.store.send();
		expect(t.store.error).toBe(RUNNER_OFF_TEXT);
		state = 'ready';
		await t.store.send();
		expect(t.store.error).toBeNull();
		expect(t.calls).toEqual(['put:sha-a', 'send']);
	});

	it('re-resolves room ownership once the runner is on, so a large file upgrades to the local limit', async () => {
		const SESS: RoomRef = { kind: 'session', machine: 'mac', session: 's1' };
		let on = false;
		const status = jest.fn(async () => ({
			state: on ? 'ready' : 'disabled',
			caps: on ? BLOB_CAPS : [],
		}));
		const rooms = jest.fn(async (): Promise<RoomInfo[]> => [
			{ room: MGR, title: 'Manager', local: on },
			{ room: SESS, title: 'agy', local: on },
		]);
		const t = setup(BLOB_CAPS, { status, caps: undefined, rooms });
		await ready(t, roomKey(MGR));
		t.store.rooms = [
			{ room: MGR, title: 'Manager', local: true },
			{ room: SESS, title: 'agy', local: false },
		];
		t.store.addAttachment({ ...file('big'), size: 7 * 1024 * 1024 });
		t.store.activeKey = roomKey(SESS);
		await t.store.send();
		expect(t.store.error).toBe(
			'big is larger than 6 MiB, the limit for another machine',
		);
		on = true;
		await t.store.send();
		expect(t.store.error).toBeNull();
		expect(t.calls).toEqual(['put:sha-big', 'send']);
	});

	it('still sends text to a room on another machine', async () => {
		const t = setup();
		await ready(t, roomKey(FAR));
		await t.store.send();
		expect(t.calls).toEqual(['send']);
	});
});

describe('attachment preview lifecycle', () => {
	const origCreate = URL.createObjectURL;
	const origRevoke = URL.revokeObjectURL;
	let seq = 0;
	let createSpy: jest.Mock;
	let revokeSpy: jest.Mock;

	beforeEach(() => {
		seq = 0;
		createSpy = jest.fn(() => `blob:preview-${++seq}`);
		revokeSpy = jest.fn();
		URL.createObjectURL = createSpy;
		URL.revokeObjectURL = revokeSpy;
	});

	afterEach(() => {
		URL.createObjectURL = origCreate;
		URL.revokeObjectURL = origRevoke;
	});

	const imgFile = (name: string, sha = `sha-${name}`) => ({
		name,
		type: 'image/png',
		size: 4,
		sha256: sha,
		blob: new Blob([new Uint8Array([1, 2, 3, 4])], { type: 'image/png' }),
		previewable: true,
	});

	it('creates a preview URL for previewable images and revokes on remove', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(imgFile('shot.png'));
		expect(t.store.attachmentPreviews['sha-shot.png']).toBe('blob:preview-1');
		t.store.removeAttachment(0);
		expect(t.store.attachmentPreviews['sha-shot.png']).toBeUndefined();
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
	});

	it('does not create preview URL for non-previewable files', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(file('notes.txt'));
		expect(createSpy).not.toHaveBeenCalled();
		expect(t.store.attachmentPreviews).toEqual({});
	});

	it('keeps preview URL alive for duplicate-SHA attachments until the last copy is removed', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(imgFile('a.png', 'same-sha'));
		t.store.addAttachment(imgFile('b.png', 'same-sha'));
		expect(createSpy).toHaveBeenCalledTimes(1);
		t.store.removeAttachment(0);
		expect(revokeSpy).not.toHaveBeenCalled();
		expect(t.store.attachmentPreviews['same-sha']).toBe('blob:preview-1');
		t.store.removeAttachment(0);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews['same-sha']).toBeUndefined();
	});

	it('revokes preview URL after send succeeds, and keeps it when send fails in same room', async () => {
		let fail = true;
		const putBlob = jest.fn(async () => {
			if (fail) throw new Error('offline');
		});
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t);
		t.store.addAttachment(imgFile('shot.png'));
		await t.store.send();
		expect(revokeSpy).not.toHaveBeenCalled();
		expect(t.store.attachmentPreviews['sha-shot.png']).toBe('blob:preview-1');

		fail = false;
		await t.store.send();
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews['sha-shot.png']).toBeUndefined();
	});

	it('revokes preview URL on room switch and does not restore old draft if in-flight send fails after switch', async () => {
		let rejectPut!: (err: Error) => void;
		let markEntered!: () => void;
		const putEntered = new Promise<void>((res) => {
			markEntered = res;
		});
		const putBlob = jest.fn(
			() =>
				new Promise<void>((_res, rej) => {
					rejectPut = rej;
					markEntered();
				}),
		);
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t);
		t.store.addAttachment(imgFile('shot.png'));
		const epochBefore = t.store.draftEpoch;
		const sending = t.store.send();
		await putEntered;
		await t.store.select(roomKey(FAR));
		expect(t.store.draftEpoch).toBeGreaterThan(epochBefore);
		expect(revokeSpy).not.toHaveBeenCalled();
		rejectPut(new Error('network lost'));
		await sending;
		expect(t.store.draft.attachments).toEqual([]);
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(t.store.attachmentPreviews['sha-shot.png']).toBeUndefined();
	});

	it('clearAttachmentPreviews revokes all remaining URLs', async () => {
		const t = setup();
		await ready(t);
		t.store.addAttachment(imgFile('a.png'));
		t.store.addAttachment(imgFile('b.png'));
		t.store.clearAttachmentPreviews();
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-1');
		expect(revokeSpy).toHaveBeenCalledWith('blob:preview-2');
		expect(t.store.attachmentPreviews).toEqual({});
	});

	it('prunes unsent draft blobs on room switch while retaining blobs for retryable failed sends', async () => {
		let fail = true;
		const putBlob = jest.fn(async () => {
			if (fail) throw new Error('disk full');
		});
		const t = setup(BLOB_CAPS, { putBlob });
		await ready(t);
		// Attach a draft-only file and switch rooms without sending: its held bytes must be pruned.
		t.store.addAttachment(file('discarded.txt'));
		await t.store.select(roomKey(FAR));
		await t.store.select(roomKey(MGR));
		const { blob: _discardedBlob, ...bareDiscarded } = file('discarded.txt');
		t.store.draft.text = 'meta only';
		t.store.addAttachment(bareDiscarded);
		fail = false;
		await t.store.send();
		expect(putBlob).not.toHaveBeenCalled();

		// Now test a failed send followed by room switch: its held bytes must stay for retry.
		fail = true;
		t.store.draft.text = 'retry me';
		t.store.addAttachment(file('keep.txt'));
		await t.store.send();
		const msgs = t.store.messagesByRoom[roomKey(MGR)];
		const failedId = msgs[msgs.length - 1].id;
		await t.store.select(roomKey(FAR));
		await t.store.select(roomKey(MGR));
		fail = false;
		await t.store.retry(failedId);
		expect(putBlob).toHaveBeenCalledWith(
			MGR,
			'sha-keep.txt',
			expect.any(Uint8Array),
		);
	});

	it('does not create or leak a preview URL when a remote attachment is rejected for size', async () => {
		const t = setup();
		await ready(t, roomKey(FAR));
		t.store.addAttachment({
			...file('huge.png'),
			type: 'image/png',
			size: 6 * 1024 * 1024 + 1,
			previewable: true,
		});
		expect(t.store.error).toBe(
			'huge.png is larger than 6 MiB, the limit for another machine',
		);
		expect(createSpy).not.toHaveBeenCalled();
		expect(revokeSpy).not.toHaveBeenCalled();
		expect(t.store.attachmentPreviews).toEqual({});
		expect(t.store.draft.attachments).toEqual([]);
	});
});
