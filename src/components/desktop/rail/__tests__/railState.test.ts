import {
	dockedScreenTitle,
	isCollapseHotkey,
	isDockedScreen,
	isRailChordHeld,
	isRailItemActive,
	isRailItemPopped,
	isRailKey,
	isRailRouteActive,
	LAST_SCREEN_STORAGE_KEY,
	normalizeBadgeCount,
	parseActiveScreen,
	parsePoppedScreens,
	parseScreenTitle,
	RAIL_KEYS,
	RAIL_STORAGE_KEY,
	RAIL_WIDTH,
	railKeyFromHotkey,
	railKeysFor,
	railRoute,
	railWidthPx,
	readLastScreen,
	readRailCollapsed,
	screenForRoute,
	screensLayoutArgs,
	shouldRestoreDockedScreen,
	TITLEBAR_HEIGHT,
	writeLastScreen,
	writeRailCollapsed,
} from '../railState';

const chord = (code: string, extra: Partial<KeyboardEvent> = {}) => ({
	code,
	altKey: true,
	shiftKey: true,
	...extra,
});

describe('railKeyFromHotkey', () => {
	test.each([
		['KeyH', 'tasks'],
		['KeyP', 'pages'],
		['KeyM', 'manager'],
		['KeyD', 'decisions'],
		['KeyO', 'outbox'],
		['KeyX', 'terminal'],
	])('maps Alt+Shift+%s to %s', (code, key) => {
		expect(railKeyFromHotkey(chord(code))).toBe(key);
	});

	test('ignores the letter without both modifiers', () => {
		expect(railKeyFromHotkey(chord('KeyH', { altKey: false }))).toBeNull();
		expect(railKeyFromHotkey(chord('KeyH', { shiftKey: false }))).toBeNull();
	});

	test('ignores unmapped codes', () => {
		expect(railKeyFromHotkey(chord('KeyT'))).toBeNull();
		expect(railKeyFromHotkey(chord('constructor'))).toBeNull();
	});
});

describe('isRailChordHeld', () => {
	test('is true only when Alt and Shift are both held', () => {
		expect(isRailChordHeld({ altKey: true, shiftKey: true })).toBe(true);
		expect(isRailChordHeld({ altKey: true, shiftKey: false })).toBe(false);
		expect(isRailChordHeld({ altKey: false, shiftKey: true })).toBe(false);
	});
});

describe('isCollapseHotkey', () => {
	test('matches Backslash with Cmd or Ctrl', () => {
		expect(
			isCollapseHotkey({ code: 'Backslash', metaKey: true, ctrlKey: false }),
		).toBe(true);
		expect(
			isCollapseHotkey({ code: 'Backslash', metaKey: false, ctrlKey: true }),
		).toBe(true);
	});

	test('rejects Backslash without a modifier and other keys with Cmd', () => {
		expect(
			isCollapseHotkey({ code: 'Backslash', metaKey: false, ctrlKey: false }),
		).toBe(false);
		expect(
			isCollapseHotkey({ code: 'KeyB', metaKey: true, ctrlKey: false }),
		).toBe(false);
	});
});

describe('isRailKey', () => {
	test('accepts only known keys', () => {
		expect(isRailKey('outbox')).toBe(true);
		expect(isRailKey('settings')).toBe(false);
		expect(isRailKey(undefined)).toBe(false);
	});
});

describe('railRoute', () => {
	test('routes Tasks and Pages through the workspace code', () => {
		expect(railRoute('tasks', 'acme')).toBe('/acme/board');
		expect(railRoute('pages', 'acme')).toBe('/acme/pages');
	});

	test('returns null for screen items and missing workspace', () => {
		expect(railRoute('manager', 'acme')).toBeNull();
		expect(railRoute('tasks', null)).toBeNull();
		expect(railRoute('pages', '')).toBeNull();
	});
});

describe('isRailRouteActive', () => {
	test('follows the current route name', () => {
		expect(isRailRouteActive('tasks', 'WorkspaceBoard')).toBe(true);
		expect(isRailRouteActive('tasks', 'WorkspaceTasksList')).toBe(true);
		expect(isRailRouteActive('tasks', 'WorkspacePages')).toBe(false);
		expect(isRailRouteActive('pages', 'WorkspacePage')).toBe(true);
		expect(isRailRouteActive('pages', 'WorkspacePageVersions')).toBe(true);
		expect(isRailRouteActive('pages', 'WorkspaceBoard')).toBe(false);
		expect(isRailRouteActive('manager', 'WorkspaceBoard')).toBe(false);
	});
});

describe('screenForRoute', () => {
	test.each([
		'Dashboard',
		'WorkspaceDashboard',
		'CurrentTasksList',
		'FallbackTasksList',
		'WorkspaceTasksList',
		'Board',
		'FallbackBoard',
		'WorkspaceBoard',
		'DailyRoutines',
		'ArchiveTasksList',
		'ArchiveTasksListWithWorkspace',
		'WorkspaceCategories',
		'WorkspaceCategory',
		'WorkspaceCategoryChildren',
		'WorkspaceCategoryListWithStatus',
		'FallbackCategoriesList',
		'ProjectCategoryChildrenList',
		'WorkspaceTask',
		'WorkspaceCategoryTask',
		'TasksCreate',
		'TasksEdit',
		'TaskWindow',
		'NotFound',
		'SomethingUnknown',
	])('%s is tasks', (name) => {
		expect(screenForRoute(name)).toBe('tasks');
	});

	test.each([
		'WorkspacePages',
		'WorkspacePagesTrash',
		'WorkspacePage',
		'WorkspacePageVersions',
	])('%s is pages', (name) => {
		expect(screenForRoute(name)).toBe('pages');
	});

	test.each([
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
		'PluginSettings',
		'Profile',
	])('%s is more', (name) => {
		expect(screenForRoute(name)).toBe('more');
	});

	test('missing route name falls back to tasks', () => {
		expect(screenForRoute(null)).toBe('tasks');
		expect(screenForRoute(undefined)).toBe('tasks');
	});
});

describe('collapsed persistence', () => {
	const storage = new Map<string, string>();

	beforeEach(() => {
		storage.clear();
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: (key: string) => storage.get(key) ?? null,
				setItem: (key: string, value: string) => storage.set(key, value),
			},
		});
	});

	afterEach(() => {
		delete (globalThis as { localStorage?: unknown }).localStorage;
	});

	test('round-trips the collapsed flag under the rail key', () => {
		expect(readRailCollapsed()).toBe(false);
		writeRailCollapsed(true);
		expect(storage.get(RAIL_STORAGE_KEY)).toBe('1');
		expect(readRailCollapsed()).toBe(true);
		writeRailCollapsed(false);
		expect(readRailCollapsed()).toBe(false);
	});

	test('falls back silently when storage is unavailable', () => {
		delete (globalThis as { localStorage?: unknown }).localStorage;
		expect(readRailCollapsed()).toBe(false);
		expect(() => writeRailCollapsed(true)).not.toThrow();
	});
});

describe('railWidthPx', () => {
	test('returns the expanded or collapsed width', () => {
		expect(railWidthPx(false)).toBe('72px');
		expect(railWidthPx(true)).toBe('52px');
	});
});

describe('normalizeBadgeCount', () => {
	test('keeps positive finite integers and zeroes everything else', () => {
		expect(normalizeBadgeCount(3.7)).toBe(3);
		expect(normalizeBadgeCount(0)).toBe(0);
		expect(normalizeBadgeCount(-2)).toBe(0);
		expect(normalizeBadgeCount(Number.NaN)).toBe(0);
		expect(normalizeBadgeCount('4')).toBe(0);
		expect(normalizeBadgeCount(undefined)).toBe(0);
	});
});

describe('docked screens', () => {
	it('parses the screens://active payload', () => {
		expect(parseActiveScreen({ screen: 'manager' })).toBe('manager');
		expect(parseActiveScreen({ screen: 'outbox' })).toBe('outbox');
		expect(parseActiveScreen({ screen: null })).toBeNull();
		expect(parseActiveScreen({ screen: 'terminal' })).toBe('terminal');
		expect(parseActiveScreen({ screen: 'settings' })).toBeNull();
		expect(parseActiveScreen(undefined)).toBeNull();
	});

	it('highlights the docked screen and not the route', () => {
		expect(isRailItemActive('decisions', 'WorkspaceBoard', 'decisions')).toBe(
			true,
		);
		expect(isRailItemActive('tasks', 'WorkspaceBoard', 'decisions')).toBe(
			false,
		);
		expect(isRailItemActive('pages', 'WorkspacePage', 'manager')).toBe(false);
	});

	it('highlights the docked terminal', () => {
		expect(isRailItemActive('terminal', 'WorkspaceBoard', 'terminal')).toBe(
			true,
		);
		expect(isRailItemActive('tasks', 'WorkspaceBoard', 'terminal')).toBe(false);
		expect(isRailItemActive('terminal', 'WorkspaceBoard', null)).toBe(false);
	});

	it('falls back to the route when nothing is docked', () => {
		expect(isRailItemActive('tasks', 'WorkspaceBoard', null)).toBe(true);
		expect(isRailItemActive('manager', 'WorkspaceBoard', null)).toBe(false);
	});

	it('builds the screens_layout payload', () => {
		expect(screensLayoutArgs(false)).toEqual({
			railWidth: RAIL_WIDTH.expanded,
			titlebarHeight: TITLEBAR_HEIGHT,
		});
		expect(screensLayoutArgs(true)).toEqual({
			railWidth: RAIL_WIDTH.collapsed,
			titlebarHeight: TITLEBAR_HEIGHT,
		});
	});
});

describe('popped screens', () => {
	it('parses a list or an event payload and drops unknown names', () => {
		expect(parsePoppedScreens(['terminal', 'manager'])).toEqual([
			'manager',
			'terminal',
		]);
		expect(
			parsePoppedScreens({ screens: ['outbox', 'tasks', 'bogus', 3] }),
		).toEqual(['outbox']);
		expect(parsePoppedScreens(['manager', 'manager'])).toEqual(['manager']);
	});

	it('returns an empty list for malformed payloads', () => {
		expect(parsePoppedScreens(null)).toEqual([]);
		expect(parsePoppedScreens(undefined)).toEqual([]);
		expect(parsePoppedScreens('manager')).toEqual([]);
		expect(parsePoppedScreens({ screens: 'manager' })).toEqual([]);
		expect(parsePoppedScreens({})).toEqual([]);
	});

	it('flags only popped rail items', () => {
		expect(isRailItemPopped('manager', ['manager'])).toBe(true);
		expect(isRailItemPopped('decisions', ['manager'])).toBe(false);
		expect(isRailItemPopped('tasks', [])).toBe(false);
	});

	it('never shows a popped item as the active docked screen', () => {
		expect(isRailItemActive('manager', null, 'manager', ['manager'])).toBe(
			false,
		);
		expect(isRailItemActive('manager', null, 'manager', ['outbox'])).toBe(true);
		expect(isRailItemActive('manager', null, 'manager')).toBe(true);
	});
});

describe('dockedScreenTitle', () => {
	const none = { decisions: 0, outbox: 0 };
	test('plain label without counts', () => {
		expect(
			dockedScreenTitle('manager', 'Manager', { decisions: 3, outbox: 2 }),
		).toBe('Manager');
		expect(dockedScreenTitle('terminal', 'Terminal', none)).toBe('Terminal');
		expect(dockedScreenTitle('decisions', 'Decisions', none)).toBe('Decisions');
	});
	test('pending counts for decisions and outbox', () => {
		expect(
			dockedScreenTitle('decisions', 'Decisions', { decisions: 5, outbox: 1 }),
		).toBe('Decisions (5 pending)');
		expect(
			dockedScreenTitle('outbox', 'Outbox', { decisions: 5, outbox: 1 }),
		).toBe('Outbox (1)');
	});
});

describe('terminal title', () => {
	const counts = { decisions: 0, outbox: 0 };
	it('appends the active tab title to the terminal label', () => {
		expect(dockedScreenTitle('terminal', 'Terminal', counts, 'zsh - api')).toBe(
			'Terminal · zsh - api',
		);
	});
	it('falls back to the label when the tab title is empty', () => {
		expect(dockedScreenTitle('terminal', 'Terminal', counts, '  ')).toBe(
			'Terminal',
		);
		expect(dockedScreenTitle('terminal', 'Terminal', counts)).toBe('Terminal');
	});
	it('ignores the terminal title for other screens', () => {
		expect(dockedScreenTitle('manager', 'Manager', counts, 'zsh')).toBe(
			'Manager',
		);
	});
	it('parses the screens://title payload', () => {
		expect(parseScreenTitle({ screen: 'terminal', title: ' vim ' })).toEqual({
			screen: 'terminal',
			title: 'vim',
		});
		expect(
			parseScreenTitle({ screen: 'terminal', title: `${'x'.repeat(200)}` })
				?.title,
		).toHaveLength(80);
		expect(parseScreenTitle({ screen: 'nope', title: 'x' })).toBeNull();
		expect(parseScreenTitle({ screen: 'terminal', title: 4 })).toBeNull();
		expect(parseScreenTitle(null)).toBeNull();
	});
});

describe('railKeysFor', () => {
	it('hides Decisions and Outbox on Windows', () => {
		expect(railKeysFor('windows')).toEqual([
			'tasks',
			'pages',
			'manager',
			'terminal',
		]);
	});

	it('keeps every screen elsewhere', () => {
		expect(railKeysFor('macos')).toEqual(RAIL_KEYS);
		expect(railKeysFor('linux')).toEqual(RAIL_KEYS);
		expect(railKeysFor(null)).toEqual(RAIL_KEYS);
	});
});

describe('last screen persistence', () => {
	const original = globalThis.localStorage;
	let data: Record<string, string>;

	beforeEach(() => {
		data = {};
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: (key: string) => (key in data ? data[key] : null),
				setItem: (key: string, value: string) => {
					data[key] = value;
				},
			},
		});
	});

	afterEach(() => {
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: original,
		});
	});

	it('persists and reads every valid rail key', () => {
		expect(readLastScreen()).toBeNull();
		for (const key of RAIL_KEYS) {
			writeLastScreen(key);
			expect(data[LAST_SCREEN_STORAGE_KEY]).toBe(key);
			expect(readLastScreen()).toBe(key);
		}
	});

	it('ignores unknown or corrupt stored values', () => {
		data[LAST_SCREEN_STORAGE_KEY] = 'settings';
		expect(readLastScreen()).toBeNull();
		data[LAST_SCREEN_STORAGE_KEY] = '';
		expect(readLastScreen()).toBeNull();
	});

	it('survives storage errors', () => {
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: () => {
					throw new Error('denied');
				},
				setItem: () => {
					throw new Error('denied');
				},
			},
		});
		expect(readLastScreen()).toBeNull();
		expect(() => writeLastScreen('manager')).not.toThrow();
	});

	it('identifies docked screens only', () => {
		expect(isDockedScreen('manager')).toBe(true);
		expect(isDockedScreen('decisions')).toBe(true);
		expect(isDockedScreen('outbox')).toBe(true);
		expect(isDockedScreen('terminal')).toBe(true);
		expect(isDockedScreen('tasks')).toBe(false);
		expect(isDockedScreen('pages')).toBe(false);
		expect(isDockedScreen(null)).toBe(false);
	});

	it('restores a saved docked screen only when nothing overrides it', () => {
		const base = {
			saved: 'manager' as const,
			railKeys: RAIL_KEYS,
			active: null,
			popped: [] as const,
			isMacLike: true,
			hasDeepLink: false,
			userInteracted: false,
		};
		expect(shouldRestoreDockedScreen(base)).toBe('manager');
		expect(shouldRestoreDockedScreen({ ...base, saved: 'decisions' })).toBe(
			'decisions',
		);
		expect(shouldRestoreDockedScreen({ ...base, saved: 'outbox' })).toBe(
			'outbox',
		);
		expect(shouldRestoreDockedScreen({ ...base, saved: 'terminal' })).toBe(
			'terminal',
		);
		expect(shouldRestoreDockedScreen({ ...base, saved: 'tasks' })).toBeNull();
		expect(shouldRestoreDockedScreen({ ...base, saved: 'pages' })).toBeNull();
		expect(shouldRestoreDockedScreen({ ...base, saved: null })).toBeNull();
		expect(
			shouldRestoreDockedScreen({ ...base, hasDeepLink: true }),
		).toBeNull();
		expect(
			shouldRestoreDockedScreen({ ...base, userInteracted: true }),
		).toBeNull();
		expect(
			shouldRestoreDockedScreen({ ...base, active: 'terminal' }),
		).toBeNull();
		expect(
			shouldRestoreDockedScreen({ ...base, popped: ['manager'] }),
		).toBeNull();
		expect(shouldRestoreDockedScreen({ ...base, popped: ['terminal'] })).toBe(
			'manager',
		);
		expect(shouldRestoreDockedScreen({ ...base, isMacLike: false })).toBeNull();
		expect(
			shouldRestoreDockedScreen({
				...base,
				saved: 'decisions',
				railKeys: railKeysFor('windows'),
			}),
		).toBeNull();
	});
});
