import { createTabsSync } from '../tabsSync';
import type { DecisionsTabsState } from '../titlebarTabs';

const state = (over: Partial<DecisionsTabsState> = {}): DecisionsTabsState => ({
	visible: true,
	tab: 'diff',
	threads: 0,
	checks: 0,
	...over,
});

describe('createTabsSync', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('debounces to the latest state and dedupes by key', () => {
		const send = jest.fn();
		const sync = createTabsSync(send, 250);
		sync.push(state({ threads: 1 }));
		sync.push(state({ threads: 2 }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
		expect(send).toHaveBeenLastCalledWith(state({ threads: 2 }));
		sync.push(state({ threads: 2 }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
	});

	it('flushes immediately for user tab changes', () => {
		const send = jest.fn();
		const sync = createTabsSync(send, 250);
		sync.push(state({ tab: 'chat' }), true);
		expect(send).toHaveBeenCalledWith(state({ tab: 'chat' }));
	});

	it('resend forces the current state even when unchanged', () => {
		const send = jest.fn();
		const sync = createTabsSync(send, 250);
		sync.push(state(), true);
		sync.resend();
		expect(send).toHaveBeenCalledTimes(2);
	});

	it('dispose cancels a pending send', () => {
		const send = jest.fn();
		const sync = createTabsSync(send, 250);
		sync.push(state());
		sync.dispose();
		jest.advanceTimersByTime(500);
		expect(send).not.toHaveBeenCalled();
	});
});
