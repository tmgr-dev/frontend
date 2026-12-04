export type TerminalDot = 'running' | 'waiting' | 'done' | 'error' | 'exited';
export type TerminalVoice = 'idle' | 'recording' | 'transcribing';

export type TerminalHeaderTab = { id: string; title: string; dot: TerminalDot };

export type TerminalHeaderState = {
	visible: boolean;
	tabs: TerminalHeaderTab[];
	activeId: string;
	voice: TerminalVoice;
	autocomplete: boolean;
	polish: boolean;
	llmReady: boolean;
};

export type TerminalHeaderAction =
	'select' | 'close' | 'new' | 'autocomplete' | 'polish' | 'sync';

export type TerminalHeaderActionPayload = {
	action: TerminalHeaderAction;
	id?: string;
};

export const TERMINAL_HEADER_EVENT = 'screens://terminal-header';
export const TERMINAL_HEADER_ACTION_EVENT = 'terminal://header-action';

export const MAX_HEADER_TABS = 32;
export const MAX_TAB_TITLE = 80;

const DOTS: readonly TerminalDot[] = [
	'running',
	'waiting',
	'done',
	'error',
	'exited',
];
const VOICES: readonly TerminalVoice[] = ['idle', 'recording', 'transcribing'];
const ACTIONS: readonly TerminalHeaderAction[] = [
	'select',
	'close',
	'new',
	'autocomplete',
	'polish',
	'sync',
];
const TAB_ID = /^t\d{1,9}$/;

const parseTab = (value: unknown): TerminalHeaderTab | null => {
	const { id, title, dot } = (value ?? {}) as Record<string, unknown>;
	if (typeof id !== 'string' || !TAB_ID.test(id)) return null;
	if (!(DOTS as readonly unknown[]).includes(dot)) return null;
	return {
		id,
		title: typeof title === 'string' ? title.slice(0, MAX_TAB_TITLE) : '',
		dot: dot as TerminalDot,
	};
};

export const parseTerminalHeader = (
	payload: unknown,
): TerminalHeaderState | null => {
	const { visible, tabs, activeId, voice, autocomplete, polish, llmReady } =
		(payload ?? {}) as Record<string, unknown>;
	if (typeof visible !== 'boolean' || !Array.isArray(tabs)) return null;
	if (!(VOICES as readonly unknown[]).includes(voice)) return null;
	return {
		visible,
		tabs: tabs
			.slice(0, MAX_HEADER_TABS)
			.map(parseTab)
			.filter((tab): tab is TerminalHeaderTab => tab !== null),
		activeId:
			typeof activeId === 'string' && TAB_ID.test(activeId) ? activeId : '',
		voice: voice as TerminalVoice,
		autocomplete: autocomplete === true,
		polish: polish === true,
		llmReady: llmReady === true,
	};
};

export const parseTerminalHeaderAction = (
	payload: unknown,
): TerminalHeaderActionPayload | null => {
	const { action, id } = (payload ?? {}) as Record<string, unknown>;
	if (!(ACTIONS as readonly unknown[]).includes(action)) return null;
	const needsId = action === 'select' || action === 'close';
	if (needsId && !(typeof id === 'string' && TAB_ID.test(id))) return null;
	return needsId
		? { action: action as TerminalHeaderAction, id: id as string }
		: { action: action as TerminalHeaderAction };
};

export const terminalHeaderKey = (state: TerminalHeaderState): string =>
	JSON.stringify([
		state.visible,
		state.tabs.map((tab) => [tab.id, tab.title, tab.dot]),
		state.activeId,
		state.voice,
		state.autocomplete,
		state.polish,
		state.llmReady,
	]);

export const sendTerminalHeader = async (
	state: TerminalHeaderState,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('terminal_header_state', { state });
};

export const sendTerminalHeaderAction = async (
	payload: TerminalHeaderActionPayload,
): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('terminal_header_action', {
		action: payload.action,
		id: payload.id ?? null,
	});
};
