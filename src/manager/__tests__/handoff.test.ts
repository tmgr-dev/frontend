import {
	foldedPredecessorKeys,
	formatHandoffDivider,
	handoffChain,
	resolveLatestSuccessorKey,
	stitchHandoffTimeline,
	visibleRooms,
} from '../handoff';
import { createManagerStore, type ManagerApi } from '../store';
import { roomKey, type ChatMessage, type RoomInfo } from '../types';

const M = 'mx_1';

function sessionRoom(id: string, overrides: Partial<RoomInfo> = {}): RoomInfo {
	return {
		room: { kind: 'session', machine: M, session: id },
		title: 'Fix auth',
		agent: 'claude-code',
		model: 'claude-opus-4-6',
		state: 'waiting',
		local: true,
		...overrides,
	};
}

function msg(
	session: string,
	id: string,
	ts_ms: number,
	body_md: string,
	kind: 'owner' | 'session' = 'session',
): ChatMessage {
	return {
		v: 1,
		id,
		room: { kind: 'session', machine: M, session },
		author: { kind, id: kind === 'owner' ? 'me' : session },
		ts_ms,
		kind: 'text',
		body_md,
	};
}

describe('handoff pure helpers', () => {
	test('single-hop folding hides predecessor and stitches timeline with divider', () => {
		const a = sessionRoom('s_a', {
			state: 'exited',
			agent: 'claude-code',
			model: 'claude-opus-4-6',
		});
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			agent: 'codex',
			model: 'gpt-5.4',
		});
		const rooms = [a, b];

		expect(foldedPredecessorKeys(rooms)).toEqual(new Set([roomKey(a.room)]));
		expect(visibleRooms(rooms).map((r) => r.room.session)).toEqual(['s_b']);
		expect(resolveLatestSuccessorKey(rooms, roomKey(a.room))).toBe(
			roomKey(b.room),
		);
		expect(resolveLatestSuccessorKey(rooms, roomKey(b.room))).toBe(
			roomKey(b.room),
		);
		expect(
			handoffChain(rooms, roomKey(b.room)).map((r) => r.room.session),
		).toEqual(['s_a', 's_b']);

		const stitched = stitchHandoffTimeline(
			rooms,
			{
				[roomKey(a.room)]: [
					msg('s_a', 'm1', 1000, 'hi', 'owner'),
					msg('s_a', 'm2', 2000, 'working on it'),
				],
				[roomKey(b.room)]: [msg('s_b', 'm3', 3000, 'continuing from codex')],
			},
			roomKey(b.room),
		);
		expect(stitched.map((m) => m.id)).toEqual([
			'm1',
			'm2',
			`handoff:${roomKey(a.room)}->${roomKey(b.room)}`,
			'm3',
		]);
		expect(stitched[2].kind).toBe('system');
		expect(stitched[2].body_md).toBe(
			'Handed off from claude-code / claude-opus-4-6 → codex / gpt-5.4',
		);
		expect(stitched[2].ts_ms).toBe(3000);
	});

	test('multi-hop chain A -> B -> C folds A and B and stitches two dividers', () => {
		const a = sessionRoom('s_a', {
			state: 'exited',
			agent: 'claude-code',
			model: 'opus',
		});
		const b = sessionRoom('s_b', {
			state: 'exited',
			handoff_from: 's_a',
			agent: 'codex',
			model: 'gpt-5',
		});
		const c = sessionRoom('s_c', {
			handoff_from: 's_b',
			agent: 'agy',
			model: 'gemini-4',
		});
		const rooms = [a, b, c];

		expect(visibleRooms(rooms).map((r) => r.room.session)).toEqual(['s_c']);
		expect(resolveLatestSuccessorKey(rooms, roomKey(a.room))).toBe(
			roomKey(c.room),
		);
		expect(
			handoffChain(rooms, roomKey(c.room)).map((r) => r.room.session),
		).toEqual(['s_a', 's_b', 's_c']);

		const stitched = stitchHandoffTimeline(
			rooms,
			{
				[roomKey(a.room)]: [msg('s_a', 'm1', 1000, 'a1')],
				[roomKey(b.room)]: [msg('s_b', 'm2', 2000, 'b1')],
				[roomKey(c.room)]: [msg('s_c', 'm3', 3000, 'c1')],
			},
			roomKey(c.room),
		);
		expect(stitched.map((m) => m.body_md)).toEqual([
			'a1',
			'Handed off from claude-code / opus → codex / gpt-5',
			'b1',
			'Handed off from codex / gpt-5 → agy / gemini-4',
			'c1',
		]);
	});

	test('cycle guard keeps deterministic head visible and terminates', () => {
		const a = sessionRoom('s_a', {
			handoff_from: 's_b',
			last: msg('s_a', 'm1', 1000, 'old'),
		});
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			last: msg('s_b', 'm2', 2000, 'newer'),
		});
		const rooms = [a, b];

		expect(visibleRooms(rooms).map((r) => r.room.session)).toEqual(['s_b']);
		expect(
			handoffChain(rooms, roomKey(b.room)).map((r) => r.room.session),
		).toEqual(['s_a', 's_b']);
		expect(resolveLatestSuccessorKey(rooms, roomKey(a.room))).toBe(
			roomKey(b.room),
		);
		expect(resolveLatestSuccessorKey(rooms, roomKey(b.room))).toBe(
			roomKey(b.room),
		);
	});

	test('cycle with outgoing successor resolves every cycle node to the visible exit head', () => {
		const a = sessionRoom('s_a', {
			handoff_from: 's_b',
			last: msg('s_a', 'm1', 1000, 'a'),
		});
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			last: msg('s_b', 'm2', 5000, 'b'),
		});
		const c = sessionRoom('s_c', {
			handoff_from: 's_a',
			last: msg('s_c', 'm3', 2000, 'c'),
		});
		const rooms = [a, b, c];
		expect(visibleRooms(rooms).map((r) => r.room.session)).toEqual(['s_c']);
		expect(resolveLatestSuccessorKey(rooms, roomKey(a.room))).toBe(
			roomKey(c.room),
		);
		expect(resolveLatestSuccessorKey(rooms, roomKey(b.room))).toBe(
			roomKey(c.room),
		);
		expect(resolveLatestSuccessorKey(rooms, roomKey(c.room))).toBe(
			roomKey(c.room),
		);
	});

	test('branching handoff hides predecessor and keeps both successors', () => {
		const a = sessionRoom('s_a', { state: 'exited' });
		const b1 = sessionRoom('s_b1', { handoff_from: 's_a' });
		const b2 = sessionRoom('s_b2', { handoff_from: 's_a' });
		expect(visibleRooms([a, b1, b2]).map((r) => r.room.session)).toEqual([
			's_b1',
			's_b2',
		]);
	});

	test('divider falls back gracefully when agent or model is missing', () => {
		const a = sessionRoom('s_a', { agent: undefined, model: undefined });
		const b = sessionRoom('s_b', { agent: 'codex', model: undefined });
		expect(formatHandoffDivider(a, b)).toBe(
			'Handed off from previous agent → codex',
		);
	});
});

describe('manager store seamless handoff', () => {
	function makeApi(
		roomsRef: { current: RoomInfo[] },
		historyBySession: Record<string, ChatMessage[]>,
		switchResultId = 's_b',
	): ManagerApi {
		return {
			rooms: jest.fn(async () => roomsRef.current),
			history: jest.fn(async ({ room, before, limit }) => {
				const all = historyBySession[room.session ?? ''] ?? [];
				const take = limit ?? 50;
				if (!before) return all.slice(-take);
				const idx = all.findIndex((m) => m.id === before);
				return idx > 0 ? all.slice(Math.max(0, idx - take), idx) : [];
			}),
			send: jest.fn(),
			commands: jest.fn(async () => []),
			search: jest.fn(async () => []),
			queued: jest.fn(async () => []),
			onMessage: jest.fn(async () => () => undefined),
			onActivity: jest.fn(async () => () => undefined),
			switchAgent: jest.fn(async () => {
				roomsRef.current = [
					sessionRoom('s_a', { state: 'exited' }),
					sessionRoom(switchResultId, {
						agent: 'codex',
						model: 'gpt-5.4',
						// Omit handoff_from to also verify local fallback!
					}),
				];
				return { new_session: { id: switchResultId } };
			}),
			stop: jest.fn(),
			remove: jest.fn(),
			cancel: jest.fn(async () => false),
			agentModels: jest.fn(async () => []),
			audit: jest.fn(async () => []),
			spawn: jest.fn(),
		};
	}

	test('submitSwitch rebinds in-place, preserves draft, and stitches timeline', async () => {
		const a = sessionRoom('s_a');
		const roomsRef = { current: [a] };
		const api = makeApi(roomsRef, {
			s_a: [msg('s_a', 'm1', 1000, 'first')],
			s_b: [msg('s_b', 'm2', 2000, 'second')],
		});
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(a.room));

		store.draft.text = 'follow up note';
		store.openSwitch();
		store.pickSwitchAgent('codex');
		store.pickSwitchModel('gpt-5.4');
		await store.submitSwitch();

		const bKey = roomKey({ kind: 'session', machine: M, session: 's_b' });
		expect(store.activeKey).toBe(bKey);
		expect(store.draft.text).toBe('follow up note');
		expect(store.switcher.open).toBe(false);
		expect(visibleRooms(store.rooms).map((r) => r.room.session)).toEqual([
			's_b',
		]);
		expect(store.timelineMessages(bKey).map((m) => m.body_md)).toEqual([
			'first',
			'Handed off from claude-code / claude-opus-4-6 → codex / gpt-5.4',
			'second',
		]);
	});

	test('loadRooms auto-rebinds active room and loadOlder paginates gap-free across multi-page A -> B', async () => {
		const aMsgs = Array.from({ length: 60 }, (_, i) =>
			msg('s_a', `a_${String(i).padStart(2, '0')}`, 1000 + i, `a-${i}`),
		);
		const bMsgs = Array.from({ length: 60 }, (_, i) =>
			msg('s_b', `b_${String(i).padStart(2, '0')}`, 2000 + i, `b-${i}`),
		);
		const a = sessionRoom('s_a', { state: 'exited' });
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			agent: 'codex',
			model: 'gpt-5.4',
		});
		const roomsRef = { current: [a] };
		const api = makeApi(roomsRef, { s_a: aMsgs, s_b: bMsgs });
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(a.room));

		roomsRef.current = [a, b];
		await store.loadRooms();
		await new Promise((r) => setTimeout(r, 0));

		const bKey = roomKey(b.room);
		expect(store.activeKey).toBe(bKey);
		// B has 60 msgs (> PAGE=50), so initial view shows only B's latest 50 with no middle gap.
		expect(store.timelineMessages(bKey)).toHaveLength(50);
		expect(store.timelineMessages(bKey)[0].id).toBe('b_10');

		// First loadOlder finishes B (prepends b_00..b_09) and stitches A's latest 50 + divider above B.
		expect(await store.loadOlder()).toBe(true);
		const afterFirst = store.timelineMessages(bKey);
		expect(afterFirst[0].id).toBe('a_10');
		expect(afterFirst.some((m) => m.kind === 'system')).toBe(true);
		expect(afterFirst.some((m) => m.id === 'b_00')).toBe(true);

		// Second loadOlder prepends A's oldest 10 (a_00..a_09).
		expect(await store.loadOlder()).toBe(true);
		expect(store.timelineMessages(bKey)[0].id).toBe('a_00');
		expect(await store.loadOlder()).toBe(false);
	});

	test('loadPredecessorHistory still fetches full page even when predecessor cached a pushed message, and loadOlder retries transient predecessor failure', async () => {
		const a = sessionRoom('s_a', { state: 'exited' });
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			agent: 'codex',
			model: 'gpt-5.4',
		});
		let failA = true;
		const roomsRef = { current: [a, b] };
		const api = makeApi(roomsRef, {
			s_a: [msg('s_a', 'a1', 1000, 'a1'), msg('s_a', 'a2', 1500, 'a2')],
			s_b: [msg('s_b', 'b1', 2000, 'b1')],
		});
		const origHistory = api.history as jest.Mock;
		api.history = jest.fn(async (params) => {
			if (params.room.session === 's_a' && failA) {
				failA = false;
				throw new Error('transient');
			}
			return origHistory(params);
		});
		const store = createManagerStore(api);
		await store.loadRooms();
		// Simulate pushed message arriving in unselected A before selecting B
		store.ingest(msg('s_a', 'a1', 1000, 'a1'));
		await store.select(roomKey(b.room));
		// First predecessor load failed transiently; loadOlder must retry initial page for A and recover a2!
		expect(await store.loadOlder()).toBe(true);
		expect(store.timelineMessages(roomKey(b.room)).map((m) => m.id)).toContain(
			'a2',
		);
	});

	test('loadOlder preserves messages pushed concurrently during await and rolls folded unread counts to successor', async () => {
		const other = sessionRoom('s_other');
		const a = sessionRoom('s_a', { state: 'waiting' });
		const roomsRef = { current: [other, a] };
		let resolveOlder!: (msgs: ChatMessage[]) => void;
		const api = makeApi(roomsRef, {
			s_other: [],
			s_a: [msg('s_a', 'a1', 1000, 'a1'), msg('s_a', 'a2', 2000, 'a2')],
			s_b: [msg('s_b', 'b1', 3000, 'b1')],
		});
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select(roomKey(other.room));

		// Unread message arrives in A while user is viewing another room
		store.ingest(msg('s_a', 'a2', 2000, 'a2'));
		expect(store.unreadByRoom[roomKey(a.room)]).toBe(1);
		expect(store.unreadTotal).toBe(1);

		// Handoff A -> B arrives: unread rolls from hidden A to visible B without orphan count
		const b = sessionRoom('s_b', {
			handoff_from: 's_a',
			agent: 'codex',
			model: 'gpt-5.4',
		});
		roomsRef.current = [other, { ...a, state: 'exited' }, b];
		await store.loadRooms();
		expect(store.unreadByRoom[roomKey(a.room)]).toBeUndefined();
		expect(store.unreadByRoom[roomKey(b.room)]).toBe(1);
		expect(store.unreadTotal).toBe(1);

		// Selecting B clears unreadTotal completely
		await store.select(roomKey(b.room));
		expect(store.unreadTotal).toBe(0);

		// Concurrent push during loadOlder is preserved (not overwritten by stale snapshot)
		api.history = jest.fn(
			() =>
				new Promise<ChatMessage[]>((resolve) => {
					resolveOlder = resolve;
				}),
		);
		const olderPromise = store.loadOlder();
		store.ingest(msg('s_a', 'a_live', 2500, 'live-during-await'));
		resolveOlder([msg('s_a', 'a0', 500, 'older')]);
		expect(await olderPromise).toBe(true);
		expect(store.messagesByRoom[roomKey(a.room)].map((m) => m.id)).toContain(
			'a_live',
		);
		expect(store.messagesByRoom[roomKey(a.room)].map((m) => m.id)).toContain(
			'a0',
		);
	});
});
