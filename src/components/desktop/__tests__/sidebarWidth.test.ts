/** @jest-environment jsdom */
import { readFileSync } from 'fs';
import { join } from 'path';
import { DOCKED_SCREENS, isRailItemActive } from '../rail/railState';
import {
	applyShellSidebarWidthCssVar,
	clampShellSidebarWidth,
	DEFAULT_SHELL_SIDEBAR_WIDTH,
	MAX_SHELL_SIDEBAR_WIDTH,
	MIN_SHELL_SIDEBAR_WIDTH,
	resetShellSidebarWidth,
	setShellSidebarWidth,
	SHELL_SIDEBAR_WIDTH_KEY,
	shellSidebarWidth,
} from '../sidebarWidth';

beforeEach(() => {
	localStorage.clear();
	document.documentElement.style.removeProperty('--shell-sidebar-w');
	resetShellSidebarWidth();
});

describe('sidebarWidth', () => {
	it('exports expected constants and clamps values to 240..440', () => {
		expect(DEFAULT_SHELL_SIDEBAR_WIDTH).toBe(300);
		expect(MIN_SHELL_SIDEBAR_WIDTH).toBe(240);
		expect(MAX_SHELL_SIDEBAR_WIDTH).toBe(440);
		expect(clampShellSidebarWidth(100)).toBe(240);
		expect(clampShellSidebarWidth(240)).toBe(240);
		expect(clampShellSidebarWidth(312.6)).toBe(313);
		expect(clampShellSidebarWidth(440)).toBe(440);
		expect(clampShellSidebarWidth(900)).toBe(440);
		expect(clampShellSidebarWidth(Number.NaN)).toBe(300);
		expect(clampShellSidebarWidth(Number.POSITIVE_INFINITY)).toBe(300);
	});

	it('updates reactive ref, persists to localStorage, and syncs --shell-sidebar-w', () => {
		expect(setShellSidebarWidth(360)).toBe(360);
		expect(shellSidebarWidth.value).toBe(360);
		expect(localStorage.getItem(SHELL_SIDEBAR_WIDTH_KEY)).toBe('360');
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('360px');

		expect(setShellSidebarWidth(120)).toBe(240);
		expect(shellSidebarWidth.value).toBe(240);
		expect(localStorage.getItem(SHELL_SIDEBAR_WIDTH_KEY)).toBe('240');
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('240px');

		expect(setShellSidebarWidth(800)).toBe(440);
		expect(shellSidebarWidth.value).toBe(440);
		expect(localStorage.getItem(SHELL_SIDEBAR_WIDTH_KEY)).toBe('440');
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('440px');
	});

	it('resets back to default 300px and reapplies CSS variable', () => {
		setShellSidebarWidth(380);
		expect(resetShellSidebarWidth()).toBe(300);
		expect(shellSidebarWidth.value).toBe(300);
		expect(localStorage.getItem(SHELL_SIDEBAR_WIDTH_KEY)).toBe('300');
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('300px');

		document.documentElement.style.removeProperty('--shell-sidebar-w');
		applyShellSidebarWidthCssVar();
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('300px');
	});

	it('initializes from localStorage and syncs --shell-sidebar-w on module load', async () => {
		jest.resetModules();
		localStorage.setItem(SHELL_SIDEBAR_WIDTH_KEY, '372');
		document.documentElement.style.removeProperty('--shell-sidebar-w');

		const mod = await import('../sidebarWidth');
		expect(mod.shellSidebarWidth.value).toBe(372);
		expect(
			document.documentElement.style.getPropertyValue('--shell-sidebar-w'),
		).toBe('372px');
	});
});

describe('KeepAlive topbar Teleport gating & duplicate statusbar suppression', () => {
	const readSrc = (rel: string) =>
		readFileSync(join(__dirname, '../../..', rel), 'utf8');

	it('gates all Decisions and Outbox shell-topbar Teleports on !isDeactivated', () => {
		for (const file of [
			'decisions/components/App.vue',
			'outbox/components/App.vue',
		]) {
			const src = readSrc(file);
			const teleports = src.match(
				/<Teleport[\s\S]*?to="#shell-topbar-(?:left|right)"[\s\S]*?>/g,
			);
			expect(teleports?.length).toBe(2);
			for (const tag of teleports ?? []) {
				expect(tag).toContain('!isDeactivated');
			}
		}
	});

	it('suppresses embedded screen bottom status bars in Manager and Decisions', () => {
		const managerSrc = readSrc('manager/App.vue');
		expect(managerSrc).toMatch(/<StatusBar[\s\S]*?v-if="!embedded"/);

		const decisionsSrc = readSrc('decisions/components/App.vue');
		expect(decisionsSrc).toContain(
			'<footer v-if="!embedded" class="statusbar">',
		);
	});
});

describe('DesktopRail active highlight exclusivity', () => {
	it.each(DOCKED_SCREENS)(
		'never marks tasks or pages active when activeScreen is %s',
		(screen) => {
			for (const routeName of [
				'WorkspaceBoard',
				'WorkspacePages',
				'WorkspacePage',
			]) {
				expect(isRailItemActive('tasks', routeName, screen, [])).toBe(false);
				expect(isRailItemActive('pages', routeName, screen, [])).toBe(false);
				expect(isRailItemActive(screen, routeName, screen, [])).toBe(true);
			}
		},
	);
});
