import { focusPane, registerPane } from '../paneRegistry';

describe('focusPane', () => {
	it('focuses a registered pane', () => {
		const focus = jest.fn();
		const off = registerPane('p1', { pasteText: () => true, focus });
		expect(focusPane('p1')).toBe(true);
		expect(focus).toHaveBeenCalledTimes(1);
		off();
		expect(focusPane('p1')).toBe(false);
	});
});
