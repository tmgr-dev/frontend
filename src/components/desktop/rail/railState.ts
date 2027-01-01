export type RailKey =
	'tasks' | 'pages' | 'manager' | 'decisions' | 'outbox' | 'terminal';

export type RailScreen = Exclude<RailKey, 'tasks' | 'pages'>;

export type DockedScreen = 'manager' | 'decisions' | 'outbox' | 'terminal';

export const DOCKED_SCREENS: readonly DockedScreen[] = [
	'manager',
	'decisions',
	'outbox',
	'terminal',
];

export type ChildWebviewScreen = 'manager' | 'terminal';
export type EmbeddedMainScreen = 'decisions' | 'outbox';

export const CHILD_WEBVIEW_SCREENS: readonly ChildWebviewScreen[] = [
	'manager',
	'terminal',
];

export const EMBEDDED_MAIN_SCREENS: readonly EmbeddedMainScreen[] = [
	'decisions',
	'outbox',
];

export const isChildWebviewScreen = (
	value: unknown,
): value is ChildWebviewScreen =>
	(CHILD_WEBVIEW_SCREENS as readonly unknown[]).includes(value);

export const isEmbeddedMainScreen = (
	value: unknown,
): value is EmbeddedMainScreen =>
	(EMBEDDED_MAIN_SCREENS as readonly unknown[]).includes(value);

export const RAIL_KEYS: readonly RailKey[] = [
	'tasks',
	'pages',
	'manager',
	'decisions',
	'outbox',
	'terminal',
];

const WINDOWS_UNAVAILABLE: readonly RailKey[] = ['decisions', 'outbox'];

export const railKeysFor = (
	platform: 'macos' | 'windows' | 'linux' | null,
): readonly RailKey[] =>
	platform === 'windows'
		? RAIL_KEYS.filter((key) => !WINDOWS_UNAVAILABLE.includes(key))
		: RAIL_KEYS;

export const RAIL_STORAGE_KEY = 'tmgr.rail.collapsed';
export const LAST_SCREEN_STORAGE_KEY = 'tmgr:desktop:lastScreen';

export const RAIL_WIDTH = { expanded: 72, collapsed: 52 } as const;

export const TITLEBAR_HEIGHT = 40;

export const SCREEN_SIDEBAR_WIDTH = '14rem';

const HOTKEY_CODES = new Map<string, RailKey>([
	['KeyH', 'tasks'],
	['KeyP', 'pages'],
	['KeyM', 'manager'],
	['KeyD', 'decisions'],
	['KeyO', 'outbox'],
	['KeyX', 'terminal'],
]);

export const RAIL_HOTKEY_LETTER: Record<RailKey, string> = {
	tasks: 'H',
	pages: 'P',
	manager: 'M',
	decisions: 'D',
	outbox: 'O',
	terminal: 'X',
};

export const isRailKey = (value: unknown): value is RailKey =>
	typeof value === 'string' && (RAIL_KEYS as readonly string[]).includes(value);

export const isDockedScreen = (value: unknown): value is DockedScreen =>
	(DOCKED_SCREENS as readonly unknown[]).includes(value);

export const railKeyFromHotkey = (event: {
	code: string;
	altKey: boolean;
	shiftKey: boolean;
}): RailKey | null => {
	if (!event.altKey || !event.shiftKey) return null;
	return HOTKEY_CODES.get(event.code) ?? null;
};

export const isRailChordHeld = (event: {
	altKey: boolean;
	shiftKey: boolean;
}): boolean => event.altKey && event.shiftKey;

export const isCollapseHotkey = (event: {
	code: string;
	metaKey: boolean;
	ctrlKey: boolean;
}): boolean => (event.metaKey || event.ctrlKey) && event.code === 'Backslash';

export const railRoute = (
	key: RailKey,
	workspaceCode: string | null | undefined,
): string | null => {
	if (!workspaceCode) return null;
	if (key === 'tasks') return `/${workspaceCode}/board`;
	if (key === 'pages') return `/${workspaceCode}/pages`;
	return null;
};

export const parseActiveScreen = (payload: unknown): DockedScreen | null => {
	const screen = (payload as { screen?: unknown } | null | undefined)?.screen;
	return (DOCKED_SCREENS as readonly unknown[]).includes(screen)
		? (screen as DockedScreen)
		: null;
};

export const parsePoppedScreens = (payload: unknown): DockedScreen[] => {
	const list = Array.isArray(payload)
		? payload
		: (payload as { screens?: unknown } | null | undefined)?.screens;
	if (!Array.isArray(list)) return [];
	return DOCKED_SCREENS.filter((screen) => list.includes(screen));
};

export const isRailItemPopped = (
	key: RailKey,
	popped: readonly DockedScreen[],
): boolean => (popped as readonly string[]).includes(key);

export const isRailItemActive = (
	key: RailKey,
	routeName: string | null | undefined,
	activeScreen: DockedScreen | null,
	popped: readonly DockedScreen[] = [],
): boolean => {
	if (isRailItemPopped(key, popped)) return false;
	if (activeScreen) return key === activeScreen;
	return isRailRouteActive(key, routeName);
};

export type ScreenKind = 'tasks' | 'pages' | 'more';

const MORE_ROUTES: ReadonlySet<string> = new Set([
	'Stats',
	'AiUsage',
	'AiUsageMachines',
	'Meetings',
	'WorkspaceFiles',
	'Chats',
	'ChatView',
	'WorkspaceMemory',
	'WorkspacePersonaMemory',
	'WorkspaceMap',
	'WorkspaceGettingStarted',
	'WorkspacePluginPage',
	'Settings',
	'SettingsSections',
	'WorkspaceSettings',
	'ModuleSettings',
	'PersonaSettings',
	'SlackSettings',
	'GithubPrWatcherSettings',
	'TelegramGroupsSettings',
	'AgentNotificationSettings',
	'PluginSettings',
	'PluginSettingsHelp',
	'Profile',
	'Notifications',
	'PushNotificationsEnableGuide',
]);

export const screenForRoute = (
	routeName: string | null | undefined,
): ScreenKind => {
	if (!routeName) return 'tasks';
	if (routeName.startsWith('WorkspacePage')) return 'pages';
	if (MORE_ROUTES.has(routeName)) return 'more';
	return 'tasks';
};

export const isRailRouteActive = (
	key: RailKey,
	routeName: string | null | undefined,
): boolean => {
	if (key === 'tasks' || key === 'pages')
		return screenForRoute(routeName) === key;
	return false;
};

export const readRailCollapsed = (): boolean => {
	try {
		return localStorage.getItem(RAIL_STORAGE_KEY) === '1';
	} catch {
		return false;
	}
};

export const writeRailCollapsed = (collapsed: boolean): void => {
	try {
		localStorage.setItem(RAIL_STORAGE_KEY, collapsed ? '1' : '0');
	} catch {
		return;
	}
};

export const readLastScreen = (): RailKey | null => {
	try {
		const value = localStorage.getItem(LAST_SCREEN_STORAGE_KEY);
		return isRailKey(value) ? value : null;
	} catch {
		return null;
	}
};

export const writeLastScreen = (screen: RailKey): void => {
	try {
		localStorage.setItem(LAST_SCREEN_STORAGE_KEY, screen);
	} catch {
		return;
	}
};

export const shouldRestoreDockedScreen = (input: {
	saved: RailKey | null;
	railKeys: readonly RailKey[];
	active: DockedScreen | null;
	popped: readonly DockedScreen[];
	isMacLike: boolean;
	hasDeepLink: boolean;
	userInteracted: boolean;
}): DockedScreen | null => {
	if (!input.isMacLike || input.hasDeepLink || input.userInteracted)
		return null;
	if (input.active !== null) return null;
	if (!isDockedScreen(input.saved)) return null;
	if (!input.railKeys.includes(input.saved)) return null;
	if (input.popped.includes(input.saved)) return null;
	return input.saved;
};

export const railWidthPx = (collapsed: boolean): string =>
	`${collapsed ? RAIL_WIDTH.collapsed : RAIL_WIDTH.expanded}px`;

export const screensLayoutArgs = (
	collapsed: boolean,
): { railWidth: number; titlebarHeight: number } => ({
	railWidth: collapsed ? RAIL_WIDTH.collapsed : RAIL_WIDTH.expanded,
	titlebarHeight: TITLEBAR_HEIGHT,
});

export const normalizeBadgeCount = (value: unknown): number =>
	typeof value === 'number' && Number.isFinite(value) && value > 0
		? Math.floor(value)
		: 0;

export const dockedScreenTitle = (
	screen: DockedScreen,
	label: string,
	counts: { decisions: number; outbox: number },
	terminalTitle?: string | null,
): string => {
	const tab = terminalTitle?.trim();
	if (screen === 'terminal' && tab) return `${label} · ${tab}`;
	if (screen === 'decisions' && counts.decisions > 0)
		return `${label} (${counts.decisions} pending)`;
	if (screen === 'outbox' && counts.outbox > 0)
		return `${label} (${counts.outbox})`;
	return label;
};

export const MAX_SCREEN_TITLE = 80;

export const parseScreenTitle = (
	payload: unknown,
): { screen: DockedScreen; title: string } | null => {
	const { screen, title } = (payload ?? {}) as {
		screen?: unknown;
		title?: unknown;
	};
	if (typeof title !== 'string') return null;
	return (DOCKED_SCREENS as readonly unknown[]).includes(screen)
		? {
				screen: screen as DockedScreen,
				title: title.trim().slice(0, MAX_SCREEN_TITLE).trimEnd(),
			}
		: null;
};
