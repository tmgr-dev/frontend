import { parseLastPlace } from '../lastPlace';

describe('parseLastPlace', () => {
	it('accepts a stored card and tab', () => {
		expect(parseLastPlace({ id: 'c1', tab: 'chat' })).toEqual({
			id: 'c1',
			tab: 'chat',
		});
	});

	it('defaults an unknown tab to diff', () => {
		expect(parseLastPlace({ id: 'c1', tab: 'zzz' })).toEqual({
			id: 'c1',
			tab: 'diff',
		});
	});

	it.each([null, undefined, 5, {}, { id: '' }, { id: 7 }])(
		'rejects %p',
		(value) => {
			expect(parseLastPlace(value)).toBeNull();
		},
	);
});
