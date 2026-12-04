export type DecisionsTab = 'diff' | 'checks' | 'chat';

export type DecisionsTabsState = {
	visible: boolean;
	tab: DecisionsTab;
	threads: number;
	checks: number;
};

export type DecisionsTabAction = DecisionsTab | 'refresh' | 'sync';

export const DECISIONS_TABS_EVENT = 'screens://decisions-tabs';
export const DECISIONS_TAB_SELECT_EVENT = 'decisions://tab-select';

const TABS: readonly DecisionsTab[] = ['diff', 'checks', 'chat'];
const ACTIONS: readonly DecisionsTabAction[] = [...TABS, 'refresh', 'sync'];

const count = (value: unknown): number =>
	typeof value === 'number' && Number.isFinite(value)
		? Math.min(Math.max(Math.trunc(value), 0), 999)
		: 0;

export const parseDecisionsTabs = (
	payload: unknown,
): DecisionsTabsState | null => {
	const { visible, tab, threads, checks } = (payload ?? {}) as Record<
		string,
		unknown
	>;
	if (typeof visible !== 'boolean') return null;
	if (!(TABS as readonly unknown[]).includes(tab)) return null;
	return {
		visible,
		tab: tab as DecisionsTab,
		threads: count(threads),
		checks: count(checks),
	};
};

export const parseDecisionsTabAction = (
	payload: unknown,
): DecisionsTabAction | null => {
	const { action } = (payload ?? {}) as { action?: unknown };
	return (ACTIONS as readonly unknown[]).includes(action)
		? (action as DecisionsTabAction)
		: null;
};

export const decisionsTabsKey = (state: DecisionsTabsState): string =>
	`${state.visible ? 1 : 0}|${state.tab}|${state.threads}|${state.checks}`;

export const sendDecisionsTabs = async (
	state: DecisionsTabsState,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('decisions_tabs_state', { state });
};

export const selectDecisionsTab = async (
	action: DecisionsTabAction,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('decisions_tab_select', { action });
};
