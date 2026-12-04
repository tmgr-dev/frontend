export type OutboxHeaderState = {
	visible: boolean;
	done: number;
	total: number;
	pending: number;
	focus: boolean;
};

export type OutboxHeaderAction = 'focus' | 'sync';

export const OUTBOX_HEADER_EVENT = 'screens://outbox-header';
export const OUTBOX_HEADER_ACTION_EVENT = 'outbox://header-action';

const ACTIONS: readonly OutboxHeaderAction[] = ['focus', 'sync'];

const count = (value: unknown): number =>
	typeof value === 'number' && Number.isFinite(value)
		? Math.min(Math.max(Math.trunc(value), 0), 99999)
		: 0;

export const parseOutboxHeader = (
	payload: unknown,
): OutboxHeaderState | null => {
	const { visible, done, total, pending, focus } = (payload ?? {}) as Record<
		string,
		unknown
	>;
	if (typeof visible !== 'boolean' || typeof focus !== 'boolean') return null;
	return {
		visible,
		done: count(done),
		total: count(total),
		pending: count(pending),
		focus,
	};
};

export const parseOutboxHeaderAction = (
	payload: unknown,
): OutboxHeaderAction | null => {
	const { action } = (payload ?? {}) as { action?: unknown };
	return (ACTIONS as readonly unknown[]).includes(action)
		? (action as OutboxHeaderAction)
		: null;
};

export const outboxHeaderKey = (state: OutboxHeaderState): string =>
	`${state.visible ? 1 : 0}|${state.done}|${state.total}|${state.pending}|${state.focus ? 1 : 0}`;

export const sendOutboxHeader = async (
	state: OutboxHeaderState,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('outbox_header_state', { state });
};

export const sendOutboxHeaderAction = async (
	action: OutboxHeaderAction,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('outbox_header_action', { action });
};
