import { activeScreen } from '@/components/desktop/rail/activeScreen';
import {
	isOnTaskListOrBoard,
	openTaskInWorkspace,
	openTaskPreferringWindow,
	openTimerTask,
	TASK_MODAL_ROUTES,
} from '../openTaskInWorkspace';

const workspaces = [
	{ id: 1, code: 'cloud' },
	{ id: -2, code: 'local' },
];

const makeStore = (currentWorkspaceId: number | string) => ({
	state: {
		workspaces,
		workspacesById: Object.fromEntries(workspaces.map((w) => [w.id, w])),
	},
	getters: { currentWorkspaceId },
	commit: jest.fn(),
});

describe('openTaskInWorkspace', () => {
	it('navigates to the task workspace and opens the task only after the push resolves', async () => {
		const store = makeStore(-2);
		let resolvePush: () => void = () => {};
		const router = {
			push: jest.fn(
				() => new Promise<void>((resolve) => (resolvePush = resolve)),
			),
		};

		const pending = openTaskInWorkspace(
			{ taskId: 7, workspaceId: 1 },
			store,
			router,
		);
		await Promise.resolve();

		expect(router.push).toHaveBeenCalledWith('/cloud/list');
		expect(store.commit).not.toHaveBeenCalled();

		resolvePush();
		await pending;

		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('opens a local task from a cloud window through the local workspace', async () => {
		const store = makeStore(1);
		const router = { push: jest.fn().mockResolvedValue(undefined) };

		await openTaskInWorkspace({ taskId: 9, workspaceId: -2 }, store, router);

		expect(router.push).toHaveBeenCalledWith('/local/list');
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 9);
	});

	it('only commits when the task is in the current workspace, comparing ids numerically', async () => {
		const store = makeStore('1');
		const router = { push: jest.fn() };

		await openTaskInWorkspace({ taskId: 7, workspaceId: 1 }, store, router);

		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('only commits when the task has no workspace', async () => {
		const store = makeStore(1);
		const router = { push: jest.fn() };

		await openTaskInWorkspace({ taskId: 7, workspaceId: null }, store, router);

		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('does nothing for an unknown workspace', async () => {
		const store = makeStore(1);
		const router = { push: jest.fn() };

		await expect(
			openTaskInWorkspace({ taskId: 7, workspaceId: 99 }, store, router),
		).resolves.toBeUndefined();

		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});
});

describe('openTaskPreferringWindow', () => {
	const setup = (currentWorkspaceId: number, windowOpen: boolean | Error) => ({
		store: makeStore(currentWorkspaceId),
		router: { push: jest.fn() },
		showMain: jest.fn(),
		focusWindow: jest.fn(() =>
			windowOpen instanceof Error
				? Promise.reject(windowOpen)
				: Promise.resolve(windowOpen),
		),
		openWindow: jest.fn().mockResolvedValue(undefined),
	});

	it('focuses an open task window and leaves the main window alone', async () => {
		const { store, router, showMain, focusWindow } = setup(-2, true);

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: 1 },
			store,
			router,
			showMain,
			focusWindow,
		);

		expect(focusWindow).toHaveBeenCalledWith(7, 'cloud');
		expect(showMain).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('looks up the window of a local workspace task by its code', async () => {
		const { store, router, showMain, focusWindow } = setup(1, true);

		await openTaskPreferringWindow(
			{ taskId: '3', workspaceId: -2 },
			store,
			router,
			showMain,
			focusWindow,
		);

		expect(focusWindow).toHaveBeenCalledWith(3, 'local');
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('uses the current workspace code when the task has no workspace', async () => {
		const { store, router, showMain, focusWindow } = setup(-2, true);

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: null },
			store,
			router,
			showMain,
			focusWindow,
		);

		expect(focusWindow).toHaveBeenCalledWith(7, 'local');
	});

	it('opens a task window instead of navigating when none is open', async () => {
		const { store, router, showMain, focusWindow, openWindow } = setup(
			-2,
			false,
		);

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: 1 },
			store,
			router,
			showMain,
			focusWindow,
			openWindow,
		);

		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: null,
		});
		expect(showMain).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('shows the main window and opens the task there when no task window can open', async () => {
		const { store, router, showMain, focusWindow } = setup(-2, false);

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: 1 },
			store,
			router,
			showMain,
			focusWindow,
			jest.fn().mockRejectedValue(new Error('no window')),
		);

		expect(showMain).toHaveBeenCalled();
		expect(router.push).toHaveBeenCalledWith('/cloud/list');
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('falls back to the main window when focusing fails', async () => {
		const { store, router, focusWindow } = setup(1, new Error('no tauri'));

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: 1 },
			store,
			router,
			undefined,
			focusWindow,
			jest.fn().mockRejectedValue(new Error('no window')),
		);

		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('skips the window lookup for an unknown workspace and keeps the old behaviour', async () => {
		const { store, router, showMain, focusWindow } = setup(1, true);

		await openTaskPreferringWindow(
			{ taskId: 7, workspaceId: 99 },
			store,
			router,
			showMain,
			focusWindow,
		);

		expect(focusWindow).not.toHaveBeenCalled();
		expect(showMain).toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});
});

describe('isOnTaskListOrBoard', () => {
	afterEach(() => {
		activeScreen.value = null;
	});

	it('returns true for every task list and board route when no docked screen is active', () => {
		for (const name of TASK_MODAL_ROUTES) {
			expect(isOnTaskListOrBoard({ name }, null)).toBe(true);
		}
	});

	it('returns false when a docked screen covers a list or board route', () => {
		for (const screen of [
			'manager',
			'decisions',
			'outbox',
			'terminal',
		] as const) {
			expect(isOnTaskListOrBoard({ name: 'WorkspaceTasksList' }, screen)).toBe(
				false,
			);
			expect(isOnTaskListOrBoard({ name: 'WorkspaceBoard' }, screen)).toBe(
				false,
			);
		}
	});

	it('defaults dockedScreen to activeScreen.value', () => {
		activeScreen.value = 'manager';
		expect(isOnTaskListOrBoard({ name: 'WorkspaceTasksList' })).toBe(false);
		activeScreen.value = null;
		expect(isOnTaskListOrBoard({ name: 'WorkspaceBoard' })).toBe(true);
	});

	it('returns false for non-list and non-board routes', () => {
		for (const name of [
			'WorkspaceDashboard',
			'WorkspacePage',
			'Notifications',
			'Settings',
		]) {
			expect(isOnTaskListOrBoard({ name }, null)).toBe(false);
		}
		expect(isOnTaskListOrBoard(null, null)).toBe(false);
		expect(isOnTaskListOrBoard(undefined, null)).toBe(false);
	});
});

describe('openTimerTask', () => {
	const task = { id: 7, title: 'T', workspace_id: 1 };
	const setup = (currentWorkspaceId: number) => ({
		store: makeStore(currentWorkspaceId),
		router: { push: jest.fn() },
		openWindow: jest.fn().mockResolvedValue(undefined),
		focusWindow: jest.fn().mockResolvedValue(false),
	});

	afterEach(() => {
		activeScreen.value = null;
	});

	it('uses the in-app modal on the task list of its own workspace', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
		expect(focusWindow).not.toHaveBeenCalled();
		expect(openWindow).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
	});

	it('uses the in-app modal on the board of its own workspace', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceBoard', params: { workspace_code: 'cloud' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
		expect(focusWindow).not.toHaveBeenCalled();
		expect(openWindow).not.toHaveBeenCalled();
	});

	it('uses the in-app modal on list alias routes without workspace_code param', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'CurrentTasksList', params: {} },
			null,
			openWindow,
			focusWindow,
		);
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
		expect(openWindow).not.toHaveBeenCalled();
	});

	it('opens a task window when a docked screen is active over WorkspaceTasksList', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			'manager',
			openWindow,
			focusWindow,
		);
		expect(focusWindow).toHaveBeenCalledWith(7, 'cloud');
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'T',
		});
		expect(store.commit).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
	});

	it('opens a task window on WorkspaceDashboard instead of in-app modal', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceDashboard', params: { workspace_code: 'cloud' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'T',
		});
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('focuses an already-open task window without opening a duplicate', async () => {
		const { store, router, openWindow } = setup(1);
		const focusWindow = jest.fn().mockResolvedValue(true);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			'manager',
			openWindow,
			focusWindow,
		);
		expect(focusWindow).toHaveBeenCalledWith(7, 'cloud');
		expect(openWindow).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('opens a task window on any other page without navigating', async () => {
		const { store, router, openWindow, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspacePage', params: { workspace_code: 'cloud' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'T',
		});
		expect(router.push).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('opens a task window when the list belongs to another workspace', async () => {
		const { store, router, openWindow, focusWindow } = setup(-2);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'local' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(openWindow).toHaveBeenCalledTimes(1);
		expect(router.push).not.toHaveBeenCalled();
	});

	it('falls back to the in-app modal when no native window can open', async () => {
		const { store, router, focusWindow } = setup(1);
		await openTimerTask(
			task,
			store,
			router,
			{ name: 'Notifications', params: {} },
			null,
			jest.fn().mockRejectedValue(new Error('no tauri')),
			focusWindow,
		);
		expect(store.commit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 7);
	});

	it('loads workspaces on demand when clicking from a docked screen before workspaces are populated', async () => {
		const store = {
			state: { workspaces: [] as { id: number; code: string }[] },
			getters: { currentWorkspaceId: 1 },
			commit: jest.fn(),
			dispatch: jest.fn(async (action: string) => {
				if (action === 'loadWorkspaces') {
					store.state.workspaces = workspaces;
					return workspaces;
				}
				return [];
			}),
		};
		const router = { push: jest.fn() };
		const openWindow = jest.fn().mockResolvedValue(undefined);
		const focusWindow = jest.fn().mockResolvedValue(false);

		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			'manager',
			openWindow,
			focusWindow,
		);

		expect(store.dispatch).toHaveBeenCalledWith('loadWorkspaces');
		expect(focusWindow).toHaveBeenCalledWith(7, 'cloud');
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'T',
		});
		expect(store.commit).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
	});

	it('uses inline task workspace_code on a docked screen without reloading workspaces', async () => {
		const store = {
			state: { workspaces: [] as { id: number; code: string }[] },
			getters: { currentWorkspaceId: 1 },
			commit: jest.fn(),
			dispatch: jest.fn(),
		};
		const router = { push: jest.fn() };
		const openWindow = jest.fn().mockResolvedValue(undefined);
		const focusWindow = jest.fn().mockResolvedValue(false);

		await openTimerTask(
			{ id: 7, title: 'T', workspace_id: 1, workspace_code: 'cloud' },
			store,
			router,
			{ name: 'Notifications', params: {} },
			'manager',
			openWindow,
			focusWindow,
		);

		expect(store.dispatch).not.toHaveBeenCalled();
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'T',
		});
		expect(store.commit).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();
	});

	it('never commits a hidden modal or navigates when a docked screen cannot open a window', async () => {
		const store = {
			state: { workspaces: [] as { id: number; code: string }[] },
			getters: { currentWorkspaceId: 1 },
			commit: jest.fn(),
			dispatch: jest.fn().mockResolvedValue([]),
		};
		const router = { push: jest.fn() };
		const openWindow = jest.fn().mockRejectedValue(new Error('no window'));
		const focusWindow = jest.fn().mockResolvedValue(false);

		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			'manager',
			openWindow,
			focusWindow,
		);

		expect(store.commit).not.toHaveBeenCalled();
		expect(router.push).not.toHaveBeenCalled();

		const populated = setup(-2);
		await openTimerTask(
			task,
			populated.store,
			populated.router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'local' } },
			'manager',
			jest.fn().mockRejectedValue(new Error('no window')),
			populated.focusWindow,
		);
		expect(populated.store.commit).not.toHaveBeenCalled();
		expect(populated.router.push).not.toHaveBeenCalled();
	});

	it('resolves nested task.workspace.id before currentWorkspaceId', async () => {
		const { store, router, openWindow, focusWindow } = setup(-2);
		await openTimerTask(
			{ id: 7, title: 'Nested', workspace: { id: 1, code: 'cloud' } },
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'local' } },
			null,
			openWindow,
			focusWindow,
		);
		expect(openWindow).toHaveBeenCalledWith({
			taskId: 7,
			workspaceCode: 'cloud',
			title: 'Nested',
		});
		expect(store.commit).not.toHaveBeenCalled();
	});

	it('aborts if sessionGeneration changes while loading workspaces', async () => {
		const store = {
			state: {
				workspaces: [] as { id: number; code: string }[],
				sessionGeneration: 1,
				user: { id: 10 },
			},
			getters: { currentWorkspaceId: 1 },
			commit: jest.fn(),
			dispatch: jest.fn(async () => {
				store.state.sessionGeneration = 2;
				return workspaces;
			}),
		};
		const router = { push: jest.fn() };
		const openWindow = jest.fn().mockResolvedValue(undefined);
		const focusWindow = jest.fn().mockResolvedValue(false);

		await openTimerTask(
			task,
			store,
			router,
			{ name: 'WorkspaceTasksList', params: { workspace_code: 'cloud' } },
			'manager',
			openWindow,
			focusWindow,
		);

		expect(openWindow).not.toHaveBeenCalled();
		expect(focusWindow).not.toHaveBeenCalled();
		expect(store.commit).not.toHaveBeenCalled();
	});
});
