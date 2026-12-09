import type { DecisionsTab } from './titlebarTabs';

export const DECISIONS_PLACE_KEY = 'tmgr.decisions.lastPlace.v1';

const TABS: readonly DecisionsTab[] = ['diff', 'checks', 'chat'];

export type DecisionsPlace = { id: string; tab: DecisionsTab };

export const parseLastPlace = (value: unknown): DecisionsPlace | null => {
	const { id, tab } = (value ?? {}) as { id?: unknown; tab?: unknown };
	if (typeof id !== 'string' || !id) return null;
	return {
		id,
		tab: (TABS as readonly unknown[]).includes(tab)
			? (tab as DecisionsTab)
			: 'diff',
	};
};
