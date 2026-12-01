import {
	BLOCKED_REASON_TOUCHED,
	BLOCKED_TOUCHED,
	blockedTitle,
	sentBlockedEdits,
	withBlockedEdits,
} from '@/utils/taskBlocked';

describe('blockedTitle', () => {
	it('names the date and the reason of a blocked task', () => {
		expect(
			blockedTitle(
				{
					blocked: true,
					blocked_at: '2026-11-28T10:00:00Z',
					blocked_reason: ' waiting for keys ',
				},
				'en-GB',
			),
		).toBe('Blocked since 28 Nov: waiting for keys');
	});

	it('leaves out what it does not know and says nothing for an unblocked task', () => {
		expect(
			blockedTitle(
				{ blocked: true, blocked_at: '2026-11-28T10:00:00Z' },
				'en-GB',
			),
		).toBe('Blocked since 28 Nov');
		expect(blockedTitle({ blocked: true, blocked_reason: 'vendor' })).toBe(
			'Blocked: vendor',
		);
		expect(blockedTitle({ blocked: false, blocked_reason: 'old' })).toBe('');
		expect(blockedTitle(null)).toBe('');
	});
});

describe('withBlockedEdits', () => {
	const loaded = {
		id: 1,
		title: 'Fix login',
		blocked: true,
		blocked_at: '2026-11-28T10:00:00Z',
		blocked_reason: 'someone else',
		blocked_by: 7,
	};

	it('sends no flag field for a form that did not change it', () => {
		const body = withBlockedEdits({ ...loaded, title: 'Fix login now' });
		expect(body).toEqual({ id: 1, title: 'Fix login now' });
	});

	it('sends the flag the person changed, and the reason only while blocked', () => {
		expect(
			withBlockedEdits({ ...loaded, blocked: false, [BLOCKED_TOUCHED]: true }),
		).toEqual({ id: 1, title: 'Fix login', blocked: false });
		expect(
			withBlockedEdits({
				id: 2,
				blocked: true,
				blocked_reason: '  needs design ',
				[BLOCKED_TOUCHED]: true,
				[BLOCKED_REASON_TOUCHED]: true,
			}),
		).toEqual({ id: 2, blocked: true, blocked_reason: 'needs design' });
		expect(
			withBlockedEdits({
				...loaded,
				blocked_reason: '',
				[BLOCKED_REASON_TOUCHED]: true,
			}),
		).toEqual({ id: 1, title: 'Fix login', blocked_reason: '' });
		expect(
			withBlockedEdits({
				id: 3,
				blocked: false,
				blocked_reason: 'typed then unblocked',
				[BLOCKED_TOUCHED]: true,
				[BLOCKED_REASON_TOUCHED]: true,
			}),
		).toEqual({ id: 3, blocked: false });
	});
});

describe('sentBlockedEdits', () => {
	it('drops the marks a save delivered unless the value changed again', () => {
		const sent = {
			blocked: true,
			blocked_reason: 'a',
			[BLOCKED_TOUCHED]: true,
			[BLOCKED_REASON_TOUCHED]: true,
		};
		expect(sentBlockedEdits({ ...sent }, sent)).toEqual([
			BLOCKED_TOUCHED,
			BLOCKED_REASON_TOUCHED,
		]);
		expect(
			sentBlockedEdits({ ...sent, blocked: false, blocked_reason: 'b' }, sent),
		).toEqual([]);
		expect(sentBlockedEdits({ blocked: true }, { blocked: true })).toEqual([]);
	});
});
