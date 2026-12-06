import { isClosed, splitClosed } from '../closedSessions';
import type { RoomInfo } from '../types';

const sess = (session: string, state?: string): RoomInfo => ({
	room: { kind: 'session', machine: 'm', session },
	title: session,
	state,
});

describe('isClosed', () => {
	it('is true only for an exited session', () => {
		expect(isClosed(sess('a', 'exited'))).toBe(true);
		expect(isClosed(sess('a', 'idle'))).toBe(false);
		expect(isClosed(sess('a', 'working'))).toBe(false);
		expect(isClosed(sess('a'))).toBe(false);
	});

	it('does not treat the Closed session fallback title as closed', () => {
		expect(isClosed({ ...sess('a', 'idle'), title: 'Closed session' })).toBe(
			false,
		);
	});

	it('never marks a manager room closed', () => {
		const mgr: RoomInfo = {
			room: { kind: 'manager', machine: 'm' },
			title: 'Manager',
			state: 'exited',
		};
		expect(isClosed(mgr)).toBe(false);
	});
});

describe('splitClosed', () => {
	it('keeps order within live and closed', () => {
		const rooms = [
			sess('a', 'exited'),
			sess('b', 'working'),
			sess('c', 'exited'),
			sess('d'),
		];
		const { live, closed } = splitClosed(rooms);
		expect(live.map((r) => r.title)).toEqual(['b', 'd']);
		expect(closed.map((r) => r.title)).toEqual(['a', 'c']);
	});
});
