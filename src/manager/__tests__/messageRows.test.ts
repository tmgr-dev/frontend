import { buildRows } from '../messageRows';
import type { Author, ChatMessage } from '../types';

const labels = { today: 'Today', yesterday: 'Yesterday' };
const agent: Author = { kind: 'session', id: 'a1', agent: 'claude' };
const other: Author = { kind: 'session', id: 'a2', agent: 'codex' };
const owner: Author = { kind: 'owner', id: 'o' };
const MIN = 60_000;
const base = new Date(2026, 10, 26, 10, 0, 0).getTime();

const msg = (
	id: string,
	author: Author,
	ts: number,
	extra: Partial<ChatMessage> = {},
): ChatMessage => ({
	v: 1,
	id,
	room: { kind: 'manager', machine: 'mac' },
	author,
	ts_ms: ts,
	kind: 'text',
	body_md: id,
	...extra,
});

describe('buildRows', () => {
	it('groups consecutive messages of one author within five minutes', () => {
		const rows = buildRows(
			[
				msg('a', agent, base),
				msg('b', agent, base + MIN),
				msg('c', agent, base + 2 * MIN),
			],
			base,
			labels,
		);
		expect(rows.map((r) => r.grouped)).toEqual([false, true, true]);
	});

	it('breaks a run on author change', () => {
		const rows = buildRows(
			[msg('a', agent, base), msg('b', other, base + MIN)],
			base,
			labels,
		);
		expect(rows.map((r) => r.grouped)).toEqual([false, false]);
	});

	it('breaks a run when the gap is five minutes or more', () => {
		const rows = buildRows(
			[
				msg('a', agent, base),
				msg('b', agent, base + 5 * MIN - 1),
				msg('c', agent, base + 10 * MIN),
			],
			base,
			labels,
		);
		expect(rows.map((r) => r.grouped)).toEqual([false, true, false]);
	});

	it('breaks a run when an owner message sits between', () => {
		const rows = buildRows(
			[
				msg('a', agent, base),
				msg('b', owner, base + MIN),
				msg('c', agent, base + 2 * MIN),
			],
			base,
			labels,
		);
		expect(rows.map((r) => r.grouped)).toEqual([false, false, false]);
	});

	it('puts a day chip on the first message of each day only', () => {
		const day = 86_400_000;
		const rows = buildRows(
			[
				msg('a', agent, base - 3 * day),
				msg('b', agent, base - 3 * day + MIN),
				msg('c', agent, base - day),
				msg('d', agent, base),
				msg('e', agent, base + MIN),
			],
			base,
			labels,
		);
		expect(rows.map((r) => r.day !== undefined)).toEqual([
			true,
			false,
			true,
			true,
			false,
		]);
		expect(rows[2].day).toBe('Yesterday');
		expect(rows[3].day).toBe('Today');
	});

	it('does not group across midnight', () => {
		const late = new Date(2026, 10, 25, 23, 59, 0).getTime();
		const rows = buildRows(
			[msg('a', agent, late), msg('b', agent, late + 2 * MIN)],
			late + 3 * MIN,
			labels,
		);
		expect(rows[1].grouped).toBe(false);
		expect(rows[1].day).toBe('Today');
	});

	it('resolves reply_to against the full list', () => {
		const rows = buildRows(
			[msg('a', owner, base), msg('b', agent, base + MIN, { reply_to: 'a' })],
			base,
			labels,
		);
		expect(rows[1].replyTo?.id).toBe('a');
	});

	it('dedupes a delayed session user_turn echo of a delivered owner message with tab-to-space expansion', () => {
		const sessionRoom = {
			kind: 'session' as const,
			machine: 'mac',
			session: 's_1',
		};
		const agySession: Author = { kind: 'session', id: 's_1', agent: 'agy' };
		const sentBody =
			'host % ./scripts/install.sh \n\tstate = xpcproxy\n\truns = 1\n\t\tstate = active';
		const echoBody =
			'host % ./scripts/install.sh\n    state = xpcproxy\n    runs = 1\n        state = active';
		const rows = buildRows(
			[
				msg('m_owner', owner, base, { room: sessionRoom, body_md: sentBody }),
				msg('m_echo', agySession, base + MIN, {
					room: sessionRoom,
					body_md: echoBody,
					user_turn: true,
				}),
			],
			base + MIN,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual(['m_owner']);
	});

	it('dedupes a user_turn echo with small negative clock skew', () => {
		const sessionRoom = {
			kind: 'session' as const,
			machine: 'mac',
			session: 's_1',
		};
		const agySession: Author = { kind: 'session', id: 's_1', agent: 'agy' };
		const rows = buildRows(
			[
				msg('m_echo', agySession, base - 5_000, {
					room: sessionRoom,
					body_md: 'run tests',
					user_turn: true,
				}),
				msg('m_owner', owner, base, {
					room: sessionRoom,
					body_md: 'run tests',
				}),
			],
			base,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual(['m_owner']);
	});

	it('keeps two intentional repeated owner messages', () => {
		const sessionRoom = {
			kind: 'session' as const,
			machine: 'mac',
			session: 's_1',
		};
		const rows = buildRows(
			[
				msg('m_1', owner, base, { room: sessionRoom, body_md: 'ok' }),
				msg('m_2', owner, base + 5_000, { room: sessionRoom, body_md: 'ok' }),
			],
			base + 5_000,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual(['m_1', 'm_2']);
	});

	it('matches owner and user_turn echoes 1-to-1 without hiding a second terminal send', () => {
		const sessionRoom = {
			kind: 'session' as const,
			machine: 'mac',
			session: 's_1',
		};
		const agySession: Author = { kind: 'session', id: 's_1', agent: 'agy' };
		const rows = buildRows(
			[
				msg('m_owner', owner, base, { room: sessionRoom, body_md: 'ok' }),
				msg('m_echo', agySession, base + 2_000, {
					room: sessionRoom,
					body_md: 'ok',
					user_turn: true,
				}),
				msg('m_term', agySession, base + 10_000, {
					room: sessionRoom,
					body_md: 'ok',
					user_turn: true,
				}),
			],
			base + 10_000,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual(['m_owner', 'm_term']);
	});

	it('does not hide a later terminal user_turn after an intervening assistant reply', () => {
		const sessionRoom = {
			kind: 'session' as const,
			machine: 'mac',
			session: 's_1',
		};
		const agySession: Author = { kind: 'session', id: 's_1', agent: 'agy' };
		const rows = buildRows(
			[
				msg('m_owner', owner, base, { room: sessionRoom, body_md: 'ok' }),
				msg('m_reply', agySession, base + 5_000, {
					room: sessionRoom,
					body_md: 'Done.',
				}),
				msg('m_term', agySession, base + 20_000, {
					room: sessionRoom,
					body_md: 'ok',
					user_turn: true,
				}),
			],
			base + 20_000,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual([
			'm_owner',
			'm_reply',
			'm_term',
		]);
	});

	it('does not dedup across different session rooms or outside the echo window', () => {
		const roomA = { kind: 'session' as const, machine: 'mac', session: 's_1' };
		const roomB = { kind: 'session' as const, machine: 'mac', session: 's_2' };
		const agyA: Author = { kind: 'session', id: 's_1', agent: 'agy' };
		const agyB: Author = { kind: 'session', id: 's_2', agent: 'agy' };
		const rows = buildRows(
			[
				msg('m_owner_a', owner, base, { room: roomA, body_md: 'hello' }),
				msg('m_echo_b', agyB, base + 5_000, {
					room: roomB,
					body_md: 'hello',
					user_turn: true,
				}),
				msg('m_late_a', agyA, base + 15 * MIN, {
					room: roomA,
					body_md: 'hello',
					user_turn: true,
				}),
			],
			base + 15 * MIN,
			labels,
		);
		expect(rows.map((r) => r.message.id)).toEqual([
			'm_owner_a',
			'm_echo_b',
			'm_late_a',
		]);
	});
});
