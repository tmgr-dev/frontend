import { avatarGlyph } from '../components/viewHelpers';
import { infoTitle, isRawSessionId, sessionTitle } from '../sessionTitle';
import type { RoomInfo } from '../types';

const info = (patch: Partial<RoomInfo>): RoomInfo => ({
	room: { kind: 'session', machine: 'This Mac', session: 's_2u5fpqf7hj' },
	title: 's_2u5fpqf7hj',
	agent: 'claude',
	...patch,
});

describe('sessionTitle', () => {
	it('keeps a real title', () => {
		expect(sessionTitle('Cursor pagination')).toEqual({
			text: 'Cursor pagination',
			fallback: false,
		});
	});

	it('keeps uppercase names as they are', () => {
		expect(sessionTitle('TMGR-AGY-BYPASS').text).toBe('TMGR-AGY-BYPASS');
	});

	it('detects raw session ids', () => {
		expect(isRawSessionId('s_2u5fpqf7hj')).toBe(true);
		expect(isRawSessionId('custom-id', 'custom-id')).toBe(true);
		expect(isRawSessionId('Session s_1')).toBe(false);
	});

	it('falls back to agent and task, then agent and machine', () => {
		expect(infoTitle(info({ task: 'TM-1021' })).text).toBe(
			'Claude Code · TM-1021',
		);
		expect(infoTitle(info({})).text).toBe('Claude Code · This Mac');
		expect(infoTitle(info({})).fallback).toBe(true);
	});

	it('never returns a raw id', () => {
		expect(sessionTitle('s_abcdef12', {}).text).toBe('Closed session');
		expect(sessionTitle('', { agent: 'codex' }).text).toBe('Codex session');
	});
});

describe('avatarGlyph', () => {
	it('never renders a question mark', () => {
		expect(avatarGlyph(undefined)).toBe('>_');
		expect(avatarGlyph('claude-code')).toBe('CC');
		expect(avatarGlyph('newagent')).toBe('NE');
		expect(avatarGlyph(undefined, true)).toBe('M');
	});
});
