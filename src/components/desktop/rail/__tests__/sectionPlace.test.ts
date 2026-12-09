/** @jest-environment jsdom */
import {
	forgetPlace,
	PLACES_STORAGE_KEY,
	placeSectionOf,
	rememberPlace,
	savedPlace,
} from '../sectionPlace';

const sectionOfPath = (path: string) =>
	path.includes('/pages') ? 'pages' : 'tasks';

describe('sectionPlace', () => {
	beforeEach(() => localStorage.clear());

	it('classifies route names and ignores more/not-found', () => {
		expect(placeSectionOf('WorkspacePage')).toBe('pages');
		expect(placeSectionOf('WorkspaceBoard')).toBe('tasks');
		expect(placeSectionOf('Settings')).toBeNull();
		expect(placeSectionOf('WorkspaceDashboard')).toBeNull();
		expect(placeSectionOf('TasksEdit')).toBeNull();
		expect(placeSectionOf('NotFound')).toBeNull();
		expect(placeSectionOf(undefined)).toBeNull();
	});

	it('remembers a place per section and restores it', () => {
		rememberPlace('WorkspacePage', '/ws/pages/abc?x=1', 'ws');
		rememberPlace('WorkspaceBoard', '/ws/board?view=list', 'ws');
		expect(savedPlace('pages', 'ws', sectionOfPath)).toBe('/ws/pages/abc?x=1');
		expect(savedPlace('tasks', 'ws', () => 'tasks')).toBe(
			'/ws/board?view=list',
		);
	});

	it('does not remember other sections or foreign workspaces', () => {
		rememberPlace('Settings', '/ws/settings', 'ws');
		rememberPlace('WorkspaceBoard', '/other/board', 'ws');
		rememberPlace('WorkspaceBoard', '/ws/board', null);
		expect(localStorage.getItem(PLACES_STORAGE_KEY)).toBeNull();
	});

	it('falls back when the workspace changed or the path no longer matches', () => {
		rememberPlace('WorkspacePage', '/ws/pages/abc', 'ws');
		expect(savedPlace('pages', 'gone', sectionOfPath)).toBeNull();
		expect(savedPlace('pages', 'ws', () => null)).toBeNull();
		expect(savedPlace('tasks', 'ws', () => 'tasks')).toBeNull();
	});

	it('forgets a section without touching the other', () => {
		rememberPlace('WorkspacePage', '/ws/pages/abc', 'ws');
		rememberPlace('WorkspaceBoard', '/ws/board', 'ws');
		forgetPlace('pages');
		expect(savedPlace('pages', 'ws', sectionOfPath)).toBeNull();
		expect(savedPlace('tasks', 'ws', () => 'tasks')).toBe('/ws/board');
	});

	it('survives corrupt storage', () => {
		localStorage.setItem(PLACES_STORAGE_KEY, '{oops');
		expect(savedPlace('tasks', 'ws', () => 'tasks')).toBeNull();
		rememberPlace('WorkspaceBoard', '/ws/board', 'ws');
		expect(savedPlace('tasks', 'ws', () => 'tasks')).toBe('/ws/board');
	});
});
