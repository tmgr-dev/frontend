import { fallbackTab, parseLastPlace } from '../lastPlace';

describe('outbox last place', () => {
	it('parses a stored tab and item', () => {
		expect(parseLastPlace({ tab: 'done', id: 'a' })).toEqual({
			tab: 'done',
			id: 'a',
		});
		expect(parseLastPlace({ tab: 'snoozed' })).toEqual({
			tab: 'snoozed',
			id: null,
		});
	});

	it.each([null, 3, {}, { tab: 'weird' }])('rejects %p', (value) => {
		expect(parseLastPlace(value)).toBeNull();
	});

	it('falls back to pending when the stored tab is empty or absent', () => {
		const place = { tab: 'done' as const, id: 'a' };
		expect(fallbackTab(place, () => true)).toBe('done');
		expect(fallbackTab(place, () => false)).toBe('pending');
		expect(fallbackTab(null, () => true)).toBe('pending');
	});
});
