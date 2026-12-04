import {
	decisionsTabsKey,
	sendDecisionsTabs,
	type DecisionsTabsState,
} from './titlebarTabs';

export const TABS_SYNC_MS = 250;

export const createTabsSync = (
	send: (state: DecisionsTabsState) => unknown = sendDecisionsTabs,
	delay = TABS_SYNC_MS,
) => {
	let latest: DecisionsTabsState | null = null;
	let sentKey: string | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;
	const flush = (force = false) => {
		clearTimeout(timer);
		timer = undefined;
		if (!latest) return;
		const key = decisionsTabsKey(latest);
		if (!force && key === sentKey) return;
		sentKey = key;
		void Promise.resolve(send(latest)).catch(() => undefined);
	};
	return {
		push(state: DecisionsTabsState, immediate = false) {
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
