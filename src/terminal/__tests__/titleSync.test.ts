import { createTitleSync } from '../titleSync';

describe('createTitleSync', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('sends only the latest title once per window', () => {
		const send = jest.fn();
		const sync = createTitleSync(send, 250);
		sync.push('a');
		sync.push('b');
		sync.push('c');
		expect(send).not.toHaveBeenCalled();
		jest.advanceTimersByTime(250);
		expect(send.mock.calls).toEqual([['c']]);
	});

	it('skips a title equal to the last sent one', () => {
		const send = jest.fn();
		const sync = createTitleSync(send, 250);
		sync.push('a');
		jest.advanceTimersByTime(250);
		sync.push('b');
		sync.push('a');
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
	});

	it('swallows send failures and stops after dispose', async () => {
		const send = jest.fn().mockRejectedValue(new Error('x'));
		const sync = createTitleSync(send, 250);
		sync.push('a');
		jest.advanceTimersByTime(250);
		await Promise.resolve();
		sync.push('b');
		sync.dispose();
		jest.advanceTimersByTime(500);
		expect(send).toHaveBeenCalledTimes(1);
	});
});
