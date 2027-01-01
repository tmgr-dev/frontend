import { reactive } from 'vue';

export type RightDrawerTab = 'decisions' | 'task' | 'notes';

export const RIGHT_DRAWER_TABS: readonly RightDrawerTab[] = [
	'decisions',
	'task',
	'notes',
];

export const RIGHT_DRAWER_MIN_WIDTH = 300;
export const RIGHT_DRAWER_MAX_WIDTH = 640;
export const RIGHT_DRAWER_DEFAULT_WIDTH = 380;

export const RIGHT_DRAWER_WIDTH_STORAGE_KEY = 'tmgr.desktop.rightDrawer.width';
export const RIGHT_DRAWER_TAB_STORAGE_KEY = 'tmgr.desktop.rightDrawer.tab';
export const RIGHT_DRAWER_NOTES_PREFIX = 'tmgr.desktop.rightDrawer.notes:';

export interface RightDrawerState {
	open: boolean;
	activeTab: RightDrawerTab;
	width: number;
}

export const isRightDrawerTab = (value: unknown): value is RightDrawerTab =>
	typeof value === 'string' &&
	(RIGHT_DRAWER_TABS as readonly string[]).includes(value);

export const clampRightDrawerWidth = (value: number): number => {
	if (!Number.isFinite(value)) return RIGHT_DRAWER_DEFAULT_WIDTH;
	return Math.round(
		Math.min(RIGHT_DRAWER_MAX_WIDTH, Math.max(RIGHT_DRAWER_MIN_WIDTH, value)),
	);
};

export const readRightDrawerWidth = (): number => {
	try {
		const raw = localStorage.getItem(RIGHT_DRAWER_WIDTH_STORAGE_KEY);
		if (raw === null) return RIGHT_DRAWER_DEFAULT_WIDTH;
		return clampRightDrawerWidth(Number(raw));
	} catch {
		return RIGHT_DRAWER_DEFAULT_WIDTH;
	}
};

export const writeRightDrawerWidth = (width: number): void => {
	try {
		localStorage.setItem(
			RIGHT_DRAWER_WIDTH_STORAGE_KEY,
			String(clampRightDrawerWidth(width)),
		);
	} catch {
		return;
	}
};

export const readRightDrawerTab = (): RightDrawerTab => {
	try {
		const raw = localStorage.getItem(RIGHT_DRAWER_TAB_STORAGE_KEY);
		return isRightDrawerTab(raw) ? raw : 'decisions';
	} catch {
		return 'decisions';
	}
};

export const writeRightDrawerTab = (tab: RightDrawerTab): void => {
	try {
		localStorage.setItem(RIGHT_DRAWER_TAB_STORAGE_KEY, tab);
	} catch {
		return;
	}
};

export const rightDrawer = reactive<RightDrawerState>({
	open: false,
	activeTab: readRightDrawerTab(),
	width: readRightDrawerWidth(),
});

export const setRightDrawerTab = (tab: RightDrawerTab): void => {
	rightDrawer.activeTab = tab;
	writeRightDrawerTab(tab);
};

export const setRightDrawerWidth = (value: number, persist = true): number => {
	const clamped = clampRightDrawerWidth(value);
	rightDrawer.width = clamped;
	if (persist) writeRightDrawerWidth(clamped);
	return clamped;
};

export const resetRightDrawerWidth = (): number =>
	setRightDrawerWidth(RIGHT_DRAWER_DEFAULT_WIDTH, true);

export const openRightDrawer = (tab?: RightDrawerTab): void => {
	if (tab) setRightDrawerTab(tab);
	rightDrawer.open = true;
};

export const closeRightDrawer = (): void => {
	rightDrawer.open = false;
};

export const toggleRightDrawer = (tab?: RightDrawerTab): void => {
	if (tab) {
		if (rightDrawer.open && rightDrawer.activeTab === tab) {
			rightDrawer.open = false;
			return;
		}
		setRightDrawerTab(tab);
		rightDrawer.open = true;
		return;
	}
	rightDrawer.open = !rightDrawer.open;
};

export const resetRightDrawerState = (): void => {
	rightDrawer.open = false;
	rightDrawer.activeTab = readRightDrawerTab();
	rightDrawer.width = readRightDrawerWidth();
};

export const rightDrawerShortcutHint = (isMac: boolean): string =>
	isMac ? '⌘.' : 'Ctrl .';

export interface RightDrawerHotkeyEvent {
	key: string;
	code: string;
	metaKey: boolean;
	ctrlKey: boolean;
	shiftKey: boolean;
	altKey: boolean;
	repeat: boolean;
	defaultPrevented: boolean;
}

export const isRightDrawerHotkey = (
	event: RightDrawerHotkeyEvent,
	isMac: boolean,
): boolean => {
	if (event.defaultPrevented || event.repeat) return false;
	if (event.shiftKey || event.altKey) return false;
	const isPeriod = event.key === '.' || event.code === 'Period';
	if (!isPeriod) return false;
	return isMac
		? event.metaKey && !event.ctrlKey
		: event.ctrlKey && !event.metaKey;
};

export const installRightDrawerHotkey = (
	isMac: boolean,
	target: EventTarget = window,
): (() => void) => {
	const onKeydown = (event: Event) => {
		const kb = event as KeyboardEvent;
		if (!isRightDrawerHotkey(kb, isMac)) return;
		kb.preventDefault();
		toggleRightDrawer();
	};
	target.addEventListener('keydown', onKeydown);
	return () => {
		target.removeEventListener('keydown', onKeydown);
	};
};

export const quickNotesStorageKey = (
	workspaceId: string | number | null | undefined,
): string => {
	const id =
		workspaceId !== null &&
		workspaceId !== undefined &&
		String(workspaceId).trim() !== ''
			? String(workspaceId)
			: 'default';
	return `${RIGHT_DRAWER_NOTES_PREFIX}${id}`;
};

export const readQuickNotes = (
	workspaceId: string | number | null | undefined,
): string => {
	try {
		return localStorage.getItem(quickNotesStorageKey(workspaceId)) ?? '';
	} catch {
		return '';
	}
};

export const writeQuickNotes = (
	workspaceId: string | number | null | undefined,
	value: string,
): void => {
	try {
		const key = quickNotesStorageKey(workspaceId);
		if (!value) {
			localStorage.removeItem(key);
		} else {
			localStorage.setItem(key, value);
		}
	} catch {
		return;
	}
};
