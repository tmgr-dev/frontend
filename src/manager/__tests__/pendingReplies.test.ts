/**
 * @jest-environment jsdom
 */
import { TextEncoder as NodeTextEncoder } from 'util';
import {
	buildPendingReply,
	findReplyHighlightRanges,
	primaryReplyToId,
	rangeTextOffsets,
	serializeRepliesAndBody,
	serializeReplyItem,
	setOwnerHighlightRanges,
} from '../pendingReplies';
import { createManagerStore, type ManagerApi } from '../store';
import { roomKey, type ChatMessage, type RoomInfo } from '../types';
if (typeof globalThis.TextEncoder === 'undefined') {
	globalThis.TextEncoder = NodeTextEncoder as unknown as typeof TextEncoder;
}

const ROOM: RoomInfo = {
	room: { kind: 'manager', machine: 'mac' },
	title: 'Manager',
	local: true,
};

const MSG_1: ChatMessage = {
	v: 1,
	id: 'm_11111111111111111111111111111111',
	room: ROOM.room,
	author: { kind: 'manager', id: 'mgr' },
	ts_ms: 1000,
	kind: 'text',
	body_md: 'First message line one\nSecond line',
};

const MSG_2: ChatMessage = {
	v: 1,
	id: 'm_22222222222222222222222222222222',
	room: ROOM.room,
	author: { kind: 'manager', id: 'mgr' },
	ts_ms: 2000,
	kind: 'text',
	body_md: 'Another message to quote',
};

describe('pendingReplies serialization and DOM ranges', () => {
	test('serializes single message reply with [msg:id] and comment', () => {
		const item = buildPendingReply('pr_1', {
			kind: 'message',
			roomKey: 'mgr:mac',
			messageId: MSG_1.id,
			source: MSG_1,
			excerpt: 'First message line one',
			comment: 'Looks good!',
		});
		expect(serializeReplyItem(item)).toBe(
			`[msg:${MSG_1.id}]\n> First message line one\n\nLooks good!\n\n`,
		);
		expect(primaryReplyToId([item])).toBe(MSG_1.id);
	});

	test('combines multiple message replies, artifact quote, and general body', () => {
		const r1 = buildPendingReply('pr_1', {
			kind: 'message',
			roomKey: 'mgr:mac',
			messageId: MSG_1.id,
			source: MSG_1,
			excerpt: 'line one',
			comment: 'Check this',
		});
		const r2 = buildPendingReply('pr_2', {
			kind: 'message',
			roomKey: 'mgr:mac',
			messageId: MSG_2.id,
			source: MSG_2,
			excerpt: 'Another message',
			comment: 'And this',
		});
		const r3 = buildPendingReply('pr_3', {
			kind: 'artifact',
			roomKey: 'mgr:mac',
			artifactName: 'today-features.md',
			artifactVersion: 4,
			artifactLatestVersion: 4,
			excerpt: 'Inline reply spec',
			comment: 'Ship this too',
		});

		const combined = serializeRepliesAndBody([r1, r2, r3], 'Overall LGTM.');
		expect(combined).toBe(
			`[msg:${MSG_1.id}]\n> line one\n\nCheck this\n\n` +
				`[msg:${MSG_2.id}]\n> Another message\n\nAnd this\n\n` +
				`[artifact:today-features.md v4]\n> Inline reply spec\n\nShip this too\n\n` +
				`Overall LGTM.`,
		);
		expect(primaryReplyToId([r1, r2, r3])).toBe(MSG_1.id);
	});

	test('finds highlight ranges by offset and falls back to text match', () => {
		const root = document.createElement('div');
		root.innerHTML = '<p>Alpha <b>beta</b> gamma</p>';
		const boldText = root.querySelector('b')!.firstChild!;
		const selRange = document.createRange();
		selRange.setStart(boldText, 0);
		selRange.setEnd(boldText, 4);

		const offsets = rangeTextOffsets(root, selRange);
		expect(offsets).toEqual({ startOffset: 6, endOffset: 10 });

		const ranges = findReplyHighlightRanges(root, [
			{ excerpt: 'beta', ...offsets! },
			{ excerpt: 'gamma' },
		]);
		expect(ranges).toHaveLength(2);
		expect(ranges[0].toString()).toBe('beta');
		expect(ranges[1].toString()).toBe('gamma');
	});
});

describe('store pendingReplies integration', () => {
	function makeStore() {
		const sent: Array<{ body_md: string; reply_to?: string }> = [];
		const api = {
			rooms: async () => [ROOM],
			history: async () => [MSG_1, MSG_2],
			commands: async () => [],
			search: async () => [],
			queued: async () => [],
			cancel: async () => false,
			read: async () => {},
			subscribe: async () => () => {},
			send: async (params: Parameters<ManagerApi['send']>[0]) => {
				sent.push({ body_md: params.body_md, reply_to: params.reply_to });
				return {
					v: 1,
					id: 'm_99999999999999999999999999999999',
					room: params.room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: params.ts_ms ?? Date.now(),
					kind: 'text',
					body_md: params.body_md,
					...(params.reply_to ? { reply_to: params.reply_to } : {}),
				};
			},
		} as unknown as ManagerApi;
		const store = createManagerStore(api);
		return { store, sent };
	}

	test('add, edit, remove, and send pendingReplies preserves messageId and reply_to', async () => {
		const { store, sent } = makeStore();
		const key = roomKey(ROOM.room);
		await store.loadRooms();
		await store.select(key);

		const chip1 = store.addPendingReply({
			kind: 'message',
			roomKey: key,
			messageId: MSG_1.id,
			source: MSG_1,
			excerpt: 'First message',
			comment: 'Initial',
		});
		const chip2 = store.addPendingReply({
			kind: 'artifact',
			roomKey: key,
			artifactName: 'plan.md',
			artifactVersion: 2,
			artifactLatestVersion: 2,
			excerpt: 'Step 1',
			comment: 'Update step 1',
		});
		expect(chip1).not.toBeNull();
		expect(chip2).not.toBeNull();
		expect(store.pendingReplies).toHaveLength(2);

		store.updatePendingReply(chip1!.id, 'Edited comment');
		expect(store.pendingReplies[0].comment).toBe('Edited comment');

		await store.onInput('Main body');
		await store.send();

		expect(sent).toHaveLength(1);
		expect(sent[0].reply_to).toBe(MSG_1.id);
		expect(sent[0].body_md).toContain(`[msg:${MSG_1.id}]\n> First message`);
		expect(sent[0].body_md).toContain('Edited comment');
		expect(sent[0].body_md).toContain('[artifact:plan.md v2]\n> Step 1');
		expect(sent[0].body_md).toContain('Main body');
		expect(store.pendingReplies).toEqual([]);
		expect(store.replyTo).toBeNull();
	});

	test('sendImmediateReply sends without clearing existing composer draft or chips', async () => {
		const { store, sent } = makeStore();
		const key = roomKey(ROOM.room);
		await store.loadRooms();
		await store.select(key);

		await store.onInput('Unsent draft');
		store.addPendingReply({
			kind: 'message',
			roomKey: key,
			messageId: MSG_2.id,
			source: MSG_2,
			excerpt: 'Another message',
			comment: 'Queued chip',
		});

		const ok = await store.sendImmediateReply({
			kind: 'message',
			roomKey: key,
			messageId: MSG_1.id,
			source: MSG_1,
			excerpt: 'First message',
			comment: 'Immediate note',
		});
		expect(ok).toBe(true);
		expect(sent).toHaveLength(1);
		expect(sent[0].reply_to).toBe(MSG_1.id);
		expect(sent[0].body_md).toBe(
			`[msg:${MSG_1.id}]\n> First message\n\nImmediate note`,
		);
		expect(store.draft.text).toBe('Unsent draft');
		expect(store.pendingReplies).toHaveLength(1);
	});

	test('sending in room B preserves pendingReplies queued for room A', async () => {
		const ROOM_B: RoomInfo = {
			room: { kind: 'session', machine: 'mac', session: 's1' },
			title: 'Session 1',
			local: true,
		};
		const sent: Array<{ body_md: string; room: string }> = [];
		const api = {
			rooms: async () => [ROOM, ROOM_B],
			history: async () => [MSG_1],
			commands: async () => [],
			search: async () => [],
			queued: async () => [],
			cancel: async () => false,
			read: async () => {},
			subscribe: async () => () => {},
			send: async (params: Parameters<ManagerApi['send']>[0]) => {
				sent.push({
					body_md: params.body_md,
					room: roomKey(params.room),
				});
				return {
					v: 1,
					id: 'm_99999999999999999999999999999999',
					room: params.room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: params.ts_ms ?? Date.now(),
					kind: 'text',
					body_md: params.body_md,
				};
			},
		} as unknown as ManagerApi;
		const store = createManagerStore(api);
		await store.loadRooms();
		const keyA = roomKey(ROOM.room);
		const keyB = roomKey(ROOM_B.room);

		await store.select(keyA);
		store.addPendingReply({
			kind: 'message',
			roomKey: keyA,
			messageId: MSG_1.id,
			source: MSG_1,
			excerpt: 'First message',
			comment: 'Keep for room A',
		});

		await store.select(keyB);
		await store.onInput('Room B message');
		await store.send();

		expect(sent).toHaveLength(1);
		expect(sent[0]).toEqual({ room: keyB, body_md: 'Room B message' });
		expect(store.pendingReplies).toHaveLength(1);
		expect(store.pendingReplies[0].roomKey).toBe(keyA);
	});

	test('setOwnerHighlightRanges unions multiple owners and removes only unmounted owner', () => {
		const registered = new Map<string, Range[]>();
		(globalThis as unknown as { Highlight: unknown }).Highlight = class {
			ranges: Range[];
			constructor(...r: Range[]) {
				this.ranges = r;
			}
		};
		(globalThis as unknown as { CSS: unknown }).CSS = {
			highlights: {
				set: (name: string, val: { ranges: Range[] }) =>
					registered.set(name, val.ranges),
				delete: (name: string) => registered.delete(name),
			},
		};

		const root = document.createElement('div');
		root.innerHTML = '<p>One Two</p>';
		const textNode = root.firstChild!.firstChild!;
		const r1 = document.createRange();
		r1.setStart(textNode, 0);
		r1.setEnd(textNode, 3);
		const r2 = document.createRange();
		r2.setStart(textNode, 4);
		r2.setEnd(textNode, 7);

		setOwnerHighlightRanges('tmgr-reply-quote-art', 'art_1', [r1]);
		setOwnerHighlightRanges('tmgr-reply-quote-art', 'art_2', [r2]);
		expect(registered.get('tmgr-reply-quote-art')).toHaveLength(2);

		setOwnerHighlightRanges('tmgr-reply-quote-art', 'art_1', []);
		expect(registered.get('tmgr-reply-quote-art')).toEqual([r2]);

		setOwnerHighlightRanges('tmgr-reply-quote-art', 'art_2', []);
		expect(registered.has('tmgr-reply-quote-art')).toBe(false);
	});
});
