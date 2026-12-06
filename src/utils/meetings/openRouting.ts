import type { Router } from 'vue-router';

import {
	listenOpen,
	OPEN_INSIGHTS_EVENT,
	OPEN_MEETINGS_EVENT,
} from './recorderApi';

export type PendingOpen = { id: string; insights: boolean };

let pending: PendingOpen | null = null;

export const takePendingOpen = (): PendingOpen | null => {
	const queued = pending;
	pending = null;
	return queued;
};

export const installRecorderOpenRouting = (router: Router): (() => void) => {
	const route = (insights: boolean) => (id: string) => {
		if (router.currentRoute.value.name === 'Meetings') return;
		pending = { id, insights };
		void router.push({ name: 'Meetings' });
	};
	const stops = [
		listenOpen(OPEN_MEETINGS_EVENT, route(false)).catch(() => null),
		listenOpen(OPEN_INSIGHTS_EVENT, route(true)).catch(() => null),
	];
	return () => stops.forEach((stop) => void stop.then((off) => off?.()));
};
