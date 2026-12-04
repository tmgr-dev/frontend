import {
	outboxHeaderKey,
	sendOutboxHeader,
	type OutboxHeaderState,
} from './titlebarHeader';

export const HEADER_SYNC_MS = 250;

export const createHeaderSync = (
	send: (state: OutboxHeaderState) => unknown = sendOutboxHeader,
	delay = HEADER_SYNC_MS,
) => {
	let latest: OutboxHeaderState | null = null;
	let sentKey: string | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;
	const flush = (force = false) => {
		clearTimeout(timer);
		timer = undefined;
		if (!latest) return;
		const key = outboxHeaderKey(latest);
		if (!force && key === sentKey) return;
		sentKey = key;
		void Promise.resolve(send(latest)).catch(() => undefined);
	};
	return {
		push(state: OutboxHeaderState, immediate = false) {
			latest = state;
			if (immediate) flush();
			else if (timer === undefined) timer = setTimeout(() => flush(), delay);
		},
		resend() {
			flush(true);
		},
		dispose() {
			clearTimeout(timer);
			timer = undefined;
		},
	};
};
