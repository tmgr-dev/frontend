import { createHeaderSync } from '../headerSync';
import type { TerminalHeaderState } from '../titlebarHeader';

const state = (
	over: Partial<TerminalHeaderState> = {},
): TerminalHeaderState => ({
	visible: true,
	tabs: [{ id: 't1', title: 'zsh', dot: 'running' }],
	activeId: 't1',
	voice: 'idle',
	autocomplete: false,
	polish: false,
	llmReady: false,
	...over,
});

describe('createHeaderSync', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('debounces to the latest state and dedupes by key', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state({ voice: 'recording' }));
		sync.push(state({ voice: 'transcribing' }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
		expect(send).toHaveBeenLastCalledWith(state({ voice: 'transcribing' }));
		sync.push(state({ voice: 'transcribing' }));
		jest.advanceTimersByTime(250);
		expect(send).toHaveBeenCalledTimes(1);
	});

	it('flushes immediately for an active tab change', () => {
		const send = jest.fn();
		const sync = createHeaderSync(send, 250);
		sync.push(state({ activeId: 't2' }), true);
		expect(send).toHaveBeenCalledWith(state({ activeId: 't2' }));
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
