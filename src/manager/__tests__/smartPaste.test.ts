import {
	SMART_PASTE_CHAR_THRESHOLD,
	SMART_PASTE_LINE_THRESHOLD,
	combineMessageWithPastedBlocks,
	countLines,
	countWords,
	createPastedBlock,
	mergePastedBlocks,
	normalizePastedText,
	samePastedBlocks,
	shouldCollapsePastedText,
} from '../smartPaste';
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
const KEY_A = roomKey(ROOM_A);
const KEY_B = roomKey(ROOM_B);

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

const setupStore = () => {
	const rooms: RoomInfo[] = [
		{ room: ROOM_A, title: 'Manager' },
		{ room: ROOM_B, title: 'Session 1' },
	];
	const send = jest.fn(async (p: SendParams) => sentRow(p));
	const api: ManagerApi = {
		rooms: jest.fn(async () => rooms),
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
		caps: jest.fn(async () => ['chat.v1']),
	};
	return { store: createManagerStore(api), send };
};

describe('smartPaste helpers', () => {
	it('exports expected thresholds', () => {
		expect(SMART_PASTE_CHAR_THRESHOLD).toBe(600);
		expect(SMART_PASTE_LINE_THRESHOLD).toBe(10);
	});

	it('normalizes CRLF and CR line endings to LF', () => {
		expect(normalizePastedText('a\r\nb\rc')).toBe('a\nb\nc');
	});

	it('counts words and lines accurately', () => {
		expect(countWords('')).toBe(0);
		expect(countWords('   \n\t  ')).toBe(0);
		expect(countWords('one two\nthree   four')).toBe(4);
		expect(countLines('')).toBe(0);
		expect(countLines('single line')).toBe(1);
		expect(countLines('a\r\nb\nc')).toBe(3);
	});

	it('collapses text exceeding char or line threshold, ignoring short or blank text', () => {
		expect(shouldCollapsePastedText('')).toBe(false);
		expect(shouldCollapsePastedText(' '.repeat(700))).toBe(false);
		expect(shouldCollapsePastedText('a'.repeat(600))).toBe(false);
		expect(shouldCollapsePastedText('a'.repeat(601))).toBe(true);

		const tenLines = Array.from({ length: 10 }, (_, i) => `line ${i}`).join(
			'\n',
		);
		const elevenLines = Array.from({ length: 11 }, (_, i) => `line ${i}`).join(
			'\n',
		);
		expect(shouldCollapsePastedText(tenLines)).toBe(false);
		expect(shouldCollapsePastedText(elevenLines)).toBe(true);
	});

	it('combines typed text and pasted blocks cleanly', () => {
		const b1 = createPastedBlock('first block');
		const b2 = createPastedBlock('second block');

		expect(combineMessageWithPastedBlocks('hello', [])).toBe('hello');
		expect(combineMessageWithPastedBlocks('', [b1])).toBe('first block');
		expect(combineMessageWithPastedBlocks('   ', [b1, b2])).toBe(
			'first block\n\nsecond block',
		);
		expect(combineMessageWithPastedBlocks('Please check:', [b1])).toBe(
			'Please check:\n\nfirst block',
		);
		expect(combineMessageWithPastedBlocks('Look:\n\n', [b1, b2])).toBe(
			'Look:\n\nfirst block\n\nsecond block',
		);
	});

	it('compares and merges pasted block lists by id with precedence', () => {
		const a = createPastedBlock('alpha');
		const b = createPastedBlock('beta');
		const aEdited = { ...a, text: 'alpha edited' };
		expect(samePastedBlocks([a], [{ ...a }])).toBe(true);
		expect(samePastedBlocks([a], [aEdited])).toBe(false);
		expect(mergePastedBlocks([a], [aEdited, b])).toEqual([aEdited, b]);
		expect(mergePastedBlocks([a], [aEdited, b], 'existing')).toEqual([a, b]);
	});
});

describe('manager store smart paste integration', () => {
	it('sends pasted-only messages without requiring typed text', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const longText = 'word '.repeat(150).trim();
		store.addPastedBlock(longText);
		expect(store.draft.pastedBlocks).toHaveLength(1);

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md).toBe(longText);
		expect(store.draft.pastedBlocks).toHaveLength(0);
	});

	it('combines typed text with multiple edited pasted blocks on send', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		store.draft.text = 'Review these two logs:';
		const b1 = store.addPastedBlock('log one\r\nline two')!;
		const b2 = store.addPastedBlock('log two')!;
		store.updatePastedBlock(b1.id, 'edited log one');
		store.removePastedBlock('nonexistent');
		expect(store.draft.pastedBlocks).toHaveLength(2);

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md).toBe(
			'Review these two logs:\n\nedited log one\n\nlog two',
		);
		expect(store.draft.text).toBe('');
		expect(store.draft.pastedBlocks).toHaveLength(0);
		expect(b2.id).toBeTruthy();
	});

	it('removes a pasted block when updated to blank text', async () => {
		const { store } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const b = store.addPastedBlock('some pasted text')!;
		store.updatePastedBlock(b.id, '   \n ');
		expect(store.draft.pastedBlocks).toHaveLength(0);
	});

	it('preserves pasted blocks per room across room switches', async () => {
		const { store } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		store.addPastedBlock('room A pasted');
		await store.select(KEY_B);
		expect(store.draft.pastedBlocks).toHaveLength(0);

		store.addPastedBlock('room B pasted');
		await store.select(KEY_A);
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'room A pasted',
		]);

		await store.select(KEY_B);
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'room B pasted',
		]);
	});

	it('restores pasted blocks if send fails', async () => {
		const { store, send } = setupStore();
		send.mockRejectedValueOnce(new Error('network down'));
		await store.loadRooms();
		await store.select(KEY_A);

		store.draft.text = 'intro';
		store.addPastedBlock('pasted payload');

		await store.send();
		expect(store.draft.text).toBe('intro');
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'pasted payload',
		]);
	});
});
