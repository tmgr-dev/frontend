import {
	installTaskWindowHost,
	installTaskWindowNavigationGuard,
	TASK_WINDOW_CREATE_TASK,
} from '../taskWindowBridge';

jest.mock('@tauri-apps/api/event', () => ({
	listen: jest.fn(),
	emitTo: jest.fn(),
}));

jest.mock('@tauri-apps/api/window', () => ({
	getCurrentWindow: jest.fn(() => ({
		show: jest.fn().mockResolvedValue(undefined),
		unminimize: jest.fn().mockResolvedValue(undefined),
		setFocus: jest.fn().mockResolvedValue(undefined),
	})),
}));

describe('installTaskWindowNavigationGuard', () => {
	const setup = () => {
		let guard!: (to: { name?: unknown; fullPath: string }) => boolean | void;
		const router = { beforeEach: (g: typeof guard) => ((guard = g), () => {}) };
		const send = jest.fn();
		installTaskWindowNavigationGuard(router, send);
		return { guard, send };
	};

	it('lets the task window route through', () => {
		const { guard, send } = setup();
		expect(
			guard({ name: 'TaskWindow', fullPath: '/a/task-window/1' }),
		).toBeUndefined();
		expect(send).not.toHaveBeenCalled();
	});

	it('cancels any other navigation and hands the path to the main window', () => {
		const { guard, send } = setup();
		expect(guard({ name: 'Settings', fullPath: '/settings' })).toBe(false);
		expect(send).toHaveBeenCalledWith('/settings');
	});
});

describe('installTaskWindowNavigationGuard for page windows', () => {
	it('lets only the named route through', () => {
		let guard!: (to: { name?: unknown; fullPath: string }) => boolean | void;
		const router = { beforeEach: (g: typeof guard) => ((guard = g), () => {}) };
		const send = jest.fn();
		installTaskWindowNavigationGuard(router, send, 'PageWindow');
		expect(
			guard({ name: 'PageWindow', fullPath: '/a/page-window/x' }),
		).toBeUndefined();
		expect(guard({ name: 'TaskWindow', fullPath: '/a/task-window/1' })).toBe(
			false,
		);
		expect(send).toHaveBeenCalledWith('/a/task-window/1');
	});
});

describe('installTaskWindowHost create-task prefill', () => {
	it('commits setTaskPrefill before opening the create task modal when title or description is provided', async () => {
		const handlers = new Map<string, (e: { payload: unknown }) => void>();
		const { listen } = await import('@tauri-apps/api/event');
		(listen as jest.Mock).mockImplementation(
			async (channel: string, cb: (e: { payload: unknown }) => void) => {
				handlers.set(channel, cb);
				return () => {};
			},
		);

		const commit = jest.fn();
		await installTaskWindowHost({ push: jest.fn() }, { commit });

		handlers.get(TASK_WINDOW_CREATE_TASK)?.({
			payload: {
				title: 'Follow up with Alice',
				description: 'Move release to Friday\n\nSource: Telegram · Alice',
			},
		});

		expect(commit).toHaveBeenNthCalledWith(1, 'setTaskPrefill', {
			title: 'Follow up with Alice',
			description: 'Move release to Friday\n\nSource: Telegram · Alice',
		});
		expect(commit).toHaveBeenNthCalledWith(
			2,
			'setShowCreatingTaskModal',
			undefined,
		);

		commit.mockClear();
		handlers.get(TASK_WINDOW_CREATE_TASK)?.({
			payload: { statusId: 7 },
		});

		expect(commit).toHaveBeenNthCalledWith(1, 'setTaskPrefill', null);
		expect(commit).toHaveBeenNthCalledWith(2, 'setShowCreatingTaskModal', 7);
	});
});
