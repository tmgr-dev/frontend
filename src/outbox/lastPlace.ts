import type { OutboxState } from './types';

export const OUTBOX_PLACE_KEY = 'tmgr.outbox.lastPlace.v1';

const TABS: readonly OutboxState[] = ['pending', 'done', 'snoozed'];

export type OutboxPlace = { tab: OutboxState; id: string | null };

export const parseLastPlace = (value: unknown): OutboxPlace | null => {
	const { tab, id } = (value ?? {}) as { tab?: unknown; id?: unknown };
	if (!(TABS as readonly unknown[]).includes(tab)) return null;
	return {
		tab: tab as OutboxState,
		id: typeof id === 'string' && id ? id : null,
	};
};

export const fallbackTab = (
	place: OutboxPlace | null,
	hasItemsIn: (tab: OutboxState) => boolean,
): OutboxState => (place && hasItemsIn(place.tab) ? place.tab : 'pending');
