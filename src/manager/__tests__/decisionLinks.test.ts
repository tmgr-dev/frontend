import { readFileSync } from 'fs';
import { join } from 'path';
import { localSessionOf, localSessionRoomKey } from '../decisionLinks';
import type { RoomInfo } from '../types';

const read = (p: string) => readFileSync(join(__dirname, p), 'utf8');

const rooms = [
	{
		room: { kind: 'manager', machine: 'mx_local' },
		title: 'Manager',
		local: true,
	},
	{
		room: { kind: 'session', machine: 'mx_local', session: 's_abcdefghij' },
		title: 'Local',
		local: true,
	},
	{
		room: { kind: 'session', machine: 'mx_remote', session: 's_klmnopqrst' },
		title: 'Remote',
		local: false,
	},
] as RoomInfo[];

describe('decision links', () => {
	it('maps a runner session id to the local room key', () => {
		expect(localSessionRoomKey(rooms, 's_abcdefghij')).toBe(
			'session:mx_local:s_abcdefghij',
		);
	});

	it('finds no room for a remote, unknown or missing session', () => {
		expect(localSessionRoomKey(rooms, 's_klmnopqrst')).toBeNull();
		expect(localSessionRoomKey(rooms, 's_zzzzzzzzzz')).toBeNull();
		expect(localSessionRoomKey([], 's_abcdefghij')).toBeNull();
	});

	it('reads the session of a local session room only', () => {
		expect(localSessionOf(rooms[1])).toBe('s_abcdefghij');
		expect(localSessionOf(rooms[0])).toBeNull();
		expect(localSessionOf(rooms[2])).toBeNull();
		expect(localSessionOf(undefined)).toBeNull();
	});

	it('wires chat to card: card button, header badge and focus handling', () => {
		const card = read('../components/DecisionCard.vue');
		expect(card).toContain('data-open-in-decisions');
		expect(card).toContain('decisionsFocusCard(this.cardId)');
		expect(card.indexOf('data-open-in-decisions')).toBeLessThan(
			card.indexOf('v-if="mode === \'final\'" class="dc-note dc-final"'),
		);
		const header = read('../components/ChatHeader.vue');
		expect(header).toContain("$emit('open-decisions')");
		const app = read('../App.vue');
		expect(app).toContain('@open-decisions="openRoomDecision"');
		expect(app).toContain('managerTakeFocusRoom()');
		expect(app).toContain('onManagerFocusRoom(');
		expect(app).toContain('decisionsOpenForSession(session)');
	});

	it('wires card to chat: the button needs a runner session and calls the focus command', () => {
		const pane = read('../../decisions/components/CardPane.vue');
		expect(pane).toContain('data-open-chat');
		expect(pane).toContain(':disabled="!card.source.runner_session"');
		expect(pane).toMatch(
			/managerFocusRoom\(session,\s*\{\s*cardId:\s*this\.card\.id,\s*createdAtMs:\s*this\.card\.created_ms,\s*\}\)/,
		);
		const api = read('../../decisions/api.ts');
		expect(api).toContain("invoke<void>('manager_focus_room',");
	});
});
