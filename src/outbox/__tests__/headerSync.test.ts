import { createHeaderSync } from '../headerSync';
import type { OutboxHeaderState } from '../titlebarHeader';

const state = (over: Partial<OutboxHeaderState> = {}): OutboxHeaderState => ({
	visible: true,
	done: 0,
	total: 3,
	pending: 3,
	focus: false,
	...over,
});

describe('createHeaderSync', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('debounces to the latest state and dedupes by key', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state({ done: 1 }));
		sync.push(state({ done: 2, pending: 1 }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
		expect(send).toHaveBeenLastCalledWith(state({ done: 2, pending: 1 }));
		sync.push(state({ done: 2, pending: 1 }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
	});

	it('flushes immediately for focus changes', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state({ focus: true }), true);
		expect(send).toHaveBeenCalledWith(state({ focus: true }));
	});

	it('resend forces the current state even when unchanged', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state(), true);
		sync.resend();
		expect(send).toHaveBeenCalledTimes(2);
	});

	it('dispose cancels a pending send', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state());
		sync.dispose();
		jest.advanceTimersByTime(500);
		expect(send).not.toHaveBeenCalled();
	});
});
