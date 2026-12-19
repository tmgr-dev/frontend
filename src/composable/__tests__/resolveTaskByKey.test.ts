const getTasks = jest.fn();
const mockCommit = jest.fn();
const mockIsDesktopApp = jest.fn(() => false);
const mockIsInDetachedWindow = jest.fn(() => false);
const mockIsInTaskWindow = jest.fn(() => false);
const mockFocusTaskWindow = jest.fn(async (..._args: unknown[]) => false);
const mockOpenTaskWindow = jest.fn(async (..._args: unknown[]) => undefined);
const mockTaskWindowTarget = jest.fn((task?: any, ..._rest: unknown[]) =>
	task?.id
		? {
				taskId: Number(task.id),
				workspaceCode: 'cloud',
				title: task.title ?? null,
			}
		: null,
);
const mockCurrentRoute: { value: { name?: string } } = {
	value: { name: 'WorkspaceTasksList' },
};

jest.mock('@/actions/tmgr/categories', () => ({ getCategories: jest.fn() }));
jest.mock('@/actions/tmgr/tasks', () => ({ getTasks }));
jest.mock('@/router', () => ({
	__esModule: true,
	default: { currentRoute: mockCurrentRoute },
}));
jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		state: { workspaces: [{ id: 1, code: 'cloud' }] },
		getters: { currentWorkspace: { id: 1, code: 'cloud' } },
		commit: (...args: unknown[]) => mockCommit(...args),
	},
}));
jest.mock('@/utils/desktop', () => ({
	isDesktopApp: () => mockIsDesktopApp(),
}));
jest.mock('@/utils/taskWindow', () => ({
	focusTaskWindow: (...args: unknown[]) => mockFocusTaskWindow(...args),
	isInDetachedWindow: () => mockIsInDetachedWindow(),
	isInTaskWindow: () => mockIsInTaskWindow(),
	openTaskWindow: (...args: unknown[]) => mockOpenTaskWindow(...args),
	taskWindowTarget: (...args: unknown[]) => mockTaskWindowTarget(...args),
}));

import { activeScreen } from '@/components/desktop/rail/activeScreen';
import {
	openTaskByKey,
	openTaskLinkInModal,
	resolveTaskByKey,
} from '../useTaskKeyLinks';

describe('resolveTaskByKey', () => {
	beforeEach(() => {
		jest.clearAllMocks();
		activeScreen.value = null;
		mockIsDesktopApp.mockReturnValue(false);
		mockIsInDetachedWindow.mockReturnValue(false);
		mockIsInTaskWindow.mockReturnValue(false);
		mockFocusTaskWindow.mockResolvedValue(false);
		mockOpenTaskWindow.mockResolvedValue(undefined);
		mockCurrentRoute.value = { name: 'WorkspaceTasksList' };
	});

	it('returns the task whose title carries the key', async () => {
		getTasks.mockResolvedValue({
			data: [
				{ id: 1, title: 'TM-15: other' },
				{ id: 2, title: 'TM-157: wanted' },
			],
		});
		expect((await resolveTaskByKey('TM-157'))?.id).toBe(2);
	});

	it('returns null when nothing matches', async () => {
		getTasks.mockResolvedValue({ data: [{ id: 1, title: 'TM-15: other' }] });
		expect(await resolveTaskByKey('TM-157')).toBeNull();
	});

	it('returns null when the request fails', async () => {
		getTasks.mockRejectedValue(new Error('offline'));
		expect(await resolveTaskByKey('TM-157')).toBeNull();
		expect(await openTaskByKey('TM-157')).toBe(false);
	});
});

describe('openTaskByKey desktop routing', () => {
	beforeEach(() => {
		jest.clearAllMocks();
		activeScreen.value = null;
		mockIsDesktopApp.mockReturnValue(true);
		mockIsInDetachedWindow.mockReturnValue(false);
		mockIsInTaskWindow.mockReturnValue(false);
		mockFocusTaskWindow.mockResolvedValue(false);
		mockOpenTaskWindow.mockResolvedValue(undefined);
		mockCurrentRoute.value = { name: 'WorkspaceTasksList' };
		getTasks.mockResolvedValue({
			data: [{ id: 42, title: 'TM-42: demo' }],
		});
	});

	afterEach(() => {
		activeScreen.value = null;
	});

	it('opens native task window when a docked screen is active over WorkspaceTasksList', async () => {
		activeScreen.value = 'manager';
		expect(await openTaskByKey('TM-42')).toBe(true);
		expect(mockFocusTaskWindow).toHaveBeenCalledWith(42, 'cloud');
		expect(mockOpenTaskWindow).toHaveBeenCalledWith({
			taskId: 42,
			workspaceCode: 'cloud',
			title: 'TM-42: demo',
		});
		expect(mockCommit).not.toHaveBeenCalled();
	});

	it('opens native task window on WorkspaceDashboard', async () => {
		mockCurrentRoute.value = { name: 'WorkspaceDashboard' };
		expect(await openTaskByKey('TM-42')).toBe(true);
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).not.toHaveBeenCalled();
	});

	it('opens modal in-place on WorkspaceBoard when no docked screen is active', async () => {
		mockCurrentRoute.value = { name: 'WorkspaceBoard' };
		expect(await openTaskByKey('TM-42')).toBe(true);
		expect(mockOpenTaskWindow).not.toHaveBeenCalled();
		expect(mockCommit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 42);
	});

	it('opens modal in-place on web even on WorkspaceDashboard', async () => {
		mockIsDesktopApp.mockReturnValue(false);
		mockCurrentRoute.value = { name: 'WorkspaceDashboard' };
		expect(await openTaskByKey('TM-42')).toBe(true);
		expect(mockOpenTaskWindow).not.toHaveBeenCalled();
		expect(mockCommit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 42);
	});

	it('falls back to modal when openTaskWindow fails and no docked screen is active', async () => {
		mockCurrentRoute.value = { name: 'WorkspaceDashboard' };
		mockOpenTaskWindow.mockRejectedValue(new Error('no window'));
		expect(await openTaskByKey('TM-42')).toBe(true);
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 42);
	});

	it('does not fall back to buried modal when openTaskWindow fails under a docked screen', async () => {
		activeScreen.value = 'manager';
		mockOpenTaskWindow.mockRejectedValue(new Error('no window'));
		expect(await openTaskByKey('TM-42')).toBe(false);
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).not.toHaveBeenCalled();
	});
});

describe('openTaskLinkInModal desktop routing', () => {
	const taskLink = { form: 'storage', kind: 'task', id: '99' } as const;

	beforeEach(() => {
		jest.clearAllMocks();
		activeScreen.value = null;
		mockIsDesktopApp.mockReturnValue(true);
		mockIsInDetachedWindow.mockReturnValue(false);
		mockIsInTaskWindow.mockReturnValue(false);
		mockFocusTaskWindow.mockResolvedValue(false);
		mockOpenTaskWindow.mockResolvedValue(undefined);
		mockCurrentRoute.value = { name: 'WorkspaceTasksList' };
	});

	afterEach(() => {
		activeScreen.value = null;
	});

	it('opens native task window when on WorkspacePage on Desktop', async () => {
		mockCurrentRoute.value = { name: 'WorkspacePage' };
		expect(openTaskLinkInModal(taskLink)).toBe(true);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(mockFocusTaskWindow).toHaveBeenCalledWith(99, 'cloud');
		expect(mockOpenTaskWindow).toHaveBeenCalledWith({
			taskId: 99,
			workspaceCode: 'cloud',
			title: null,
		});
		expect(mockCommit).not.toHaveBeenCalled();
	});

	it('opens native task window when docked screen is active over WorkspaceTasksList', async () => {
		activeScreen.value = 'decisions';
		expect(openTaskLinkInModal(taskLink)).toBe(true);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(mockFocusTaskWindow).toHaveBeenCalledWith(99, 'cloud');
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).not.toHaveBeenCalled();
	});

	it('opens modal in-place on WorkspaceTasksList when no docked screen is active', () => {
		expect(openTaskLinkInModal(taskLink)).toBe(true);
		expect(mockCommit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 99);
		expect(mockOpenTaskWindow).not.toHaveBeenCalled();
	});

	it('calls openTaskWindow only once and falls back to modal when openTaskWindow rejects without a docked screen', async () => {
		mockCurrentRoute.value = { name: 'WorkspacePage' };
		mockOpenTaskWindow.mockRejectedValue(new Error('no window'));
		expect(openTaskLinkInModal(taskLink)).toBe(true);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).toHaveBeenCalledWith('setCurrentTaskIdForModal', 99);
	});

	it('does not commit buried modal when openTaskWindow rejects under a docked screen', async () => {
		activeScreen.value = 'manager';
		mockOpenTaskWindow.mockRejectedValue(new Error('no window'));
		expect(openTaskLinkInModal(taskLink)).toBe(true);
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(mockOpenTaskWindow).toHaveBeenCalledTimes(1);
		expect(mockCommit).not.toHaveBeenCalled();
	});

	it('returns false in detached window so detached routing handles it', () => {
		mockIsInDetachedWindow.mockReturnValue(true);
		expect(openTaskLinkInModal(taskLink)).toBe(false);
		expect(mockCommit).not.toHaveBeenCalled();
		expect(mockOpenTaskWindow).not.toHaveBeenCalled();
	});
});
