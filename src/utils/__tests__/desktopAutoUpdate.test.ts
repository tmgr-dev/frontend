/** @jest-environment jsdom */
import { setLocale } from '@/i18n';
import { nextTick } from 'vue';

const mockCheck = jest.fn();
const mockInstall = jest.fn();
const mockInvoke = jest.fn();

jest.mock('@tauri-apps/plugin-updater', () => ({
	check: (...args: unknown[]) => mockCheck(...args),
}));
jest.mock('@tauri-apps/plugin-log', () => ({
	error: jest.fn(),
	warn: jest.fn(),
}));
jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));
jest.mock('@/manager/stt/talkMode', () => ({
	talkMode: {
		state: { active: false, standby: false, pttActive: false },
	},
}));
jest.mock('@/components/ui/toast', () => ({
	ToastAction: { name: 'ToastAction' },
	useToast: () => ({ toast: jest.fn() }),
}));
jest.mock('@/composable/usePusher', () => ({
	usePusher: () => ({
		subscribe: jest.fn(),
		unsubscribeHandler: jest.fn(),
	}),
}));

const flush = async () => {
	await Promise.resolve();
	await Promise.resolve();
	await nextTick();
};

const loadModules = () => {
	let updater!: typeof import('../desktopUpdater');
	let autoUpdate!: typeof import('../desktopAutoUpdate');
	let i18nMod!: typeof import('@/i18n');
	jest.isolateModules(() => {
		i18nMod = require('@/i18n');
		updater = require('../desktopUpdater');
		autoUpdate = require('../desktopAutoUpdate');
	});
	return { updater, autoUpdate, i18nMod };
};

describe('desktopAutoUpdate controller', () => {
	beforeEach(async () => {
		jest.useFakeTimers();
		jest.setSystemTime(new Date('2026-12-02T12:00:00Z'));
		localStorage.clear();
		document.body.innerHTML = '';
		mockCheck.mockReset();
		mockInstall.mockReset();
		mockInvoke.mockReset();
		mockInvoke.mockResolvedValue(undefined);
		await setLocale('en', { persist: false });
	});

	afterEach(() => {
		jest.useRealTimers();
		document.body.innerHTML = '';
	});

	const createFakePusher = () => {
		let handlers: Record<string, any> | null = null;
		const subscribe = jest.fn((_channel: string, h: Record<string, any>) => {
			handlers = h;
			return 'sub-1';
		});
		const unsubscribeHandler = jest.fn(() => {
			handlers = null;
		});
		return {
			api: () => ({ subscribe, unsubscribeHandler }) as any,
			subscribe,
			unsubscribeHandler,
			emitRelease: (payload: { version?: string }) =>
				handlers?.onDesktopReleasePublished?.(payload),
		};
	};

	const createFakeToast = () => {
		const calls: Array<{
			title: string;
			action?: any;
			dismissed: boolean;
		}> = [];
		const toast = jest.fn((opts: { title: string; action?: any }) => {
			const entry = {
				title: opts.title,
				action: opts.action,
				dismissed: false,
			};
			calls.push(entry);
			return {
				id: `toast-${calls.length}`,
				dismiss: jest.fn(() => {
					entry.dismissed = true;
				}),
				update: jest.fn((next: { title?: string }) => {
					if (next.title) entry.title = next.title;
				}),
			};
		});
		return { api: () => ({ toast }) as any, toast, calls };
	};

	it('subscribes to desktop-releases when autoUpdate is enabled and unsubscribes on disable/stop', async () => {
		const { updater, autoUpdate } = loadModules();
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		mockCheck.mockResolvedValue(null);

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
			install: mockInstall,
		});

		ctrl.start();
		expect(pusher.subscribe).not.toHaveBeenCalled();

		updater.setAutoUpdateEnabled(true);
		await flush();
		expect(pusher.subscribe).toHaveBeenCalledWith(
			'desktop-releases',
			expect.objectContaining({
				onDesktopReleasePublished: expect.any(Function),
			}),
		);

		// Same version is ignored
		await pusher.emitRelease({ version: '0.9.244' });
		expect(mockCheck).not.toHaveBeenCalled();

		// Newer version triggers check()
		await pusher.emitRelease({ version: '0.9.245' });
		expect(mockCheck).toHaveBeenCalledTimes(1);

		// Disabling unsubscribes
		updater.setAutoUpdateEnabled(false);
		await flush();
		expect(pusher.unsubscribeHandler).toHaveBeenCalledWith(
			'desktop-releases',
			'sub-1',
		);

		// Re-enable then stop() cleans up
		updater.setAutoUpdateEnabled(true);
		await flush();
		ctrl.stop();
		expect(pusher.unsubscribeHandler).toHaveBeenCalledTimes(2);
	});

	it('runs 5s countdown toast and installs at 0 in EN and RU', async () => {
		const { updater, autoUpdate } = loadModules();
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		updater.setAutoUpdateEnabled(true);

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
			install: mockInstall,
		});

		ctrl.start();
		updater.updateState.value = { status: 'ready', version: '0.9.245' };
		await flush();

		expect(fakeToast.toast).toHaveBeenCalledTimes(1);
		expect(fakeToast.calls[0].title).toBe('Installing v0.9.245 in 5s…');

		jest.advanceTimersByTime(1_000);
		expect(fakeToast.calls[0].title).toBe('Installing v0.9.245 in 4s…');

		jest.advanceTimersByTime(4_000);
		await flush();
		expect(mockInstall).toHaveBeenCalledTimes(1);
		expect(fakeToast.calls[0].dismissed).toBe(true);
		ctrl.stop();
	});

	it('supports Russian countdown copy and Postpone cancels auto-restart for that version', async () => {
		const { updater, autoUpdate, i18nMod } = loadModules();
		await i18nMod.setLocale('ru', { persist: false });
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		updater.setAutoUpdateEnabled(true);

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
			install: mockInstall,
		});

		ctrl.start();
		updater.updateState.value = { status: 'ready', version: '0.9.245' };
		await flush();

		expect(fakeToast.calls[0].title).toBe('Устанавливаю v0.9.245 через 5 сек…');

		// Click Postpone
		fakeToast.calls[0].action.props.onClick();
		expect(fakeToast.calls[0].dismissed).toBe(true);

		jest.advanceTimersByTime(10_000);
		await flush();
		expect(mockInstall).not.toHaveBeenCalled();

		// Newer version still triggers countdown
		updater.updateState.value = { status: 'ready', version: '0.9.246' };
		await flush();
		expect(fakeToast.toast).toHaveBeenCalledTimes(2);
		ctrl.stop();
	});

	it('defers restart while user is actively typing or in Talk Mode, then starts countdown once idle', async () => {
		const { updater, autoUpdate } = loadModules();
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		let talkActive = true;
		updater.setAutoUpdateEnabled(true);

		const input = document.createElement('input');
		document.body.appendChild(input);
		input.focus();

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
			install: mockInstall,
			isTalkModeActive: () => talkActive,
		});

		ctrl.start();
		input.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'a', bubbles: true }),
		);
		updater.updateState.value = { status: 'ready', version: '0.9.245' };
		await flush();

		// Deferred because Talk Mode is active and typing is recent
		expect(fakeToast.toast).not.toHaveBeenCalled();

		// Stop Talk Mode, still typing recently -> still deferred
		talkActive = false;
		jest.advanceTimersByTime(2_000);
		await flush();
		expect(fakeToast.toast).not.toHaveBeenCalled();

		// Blur input -> idle -> countdown starts
		input.blur();
		input.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
		await flush();
		expect(fakeToast.toast).toHaveBeenCalledTimes(1);

		ctrl.stop();
		jest.advanceTimersByTime(10_000);
		expect(mockInstall).not.toHaveBeenCalled();
	});

	it('defers when user becomes busy mid-countdown and restarts from 5s once idle', async () => {
		const { updater, autoUpdate } = loadModules();
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		updater.setAutoUpdateEnabled(true);

		const input = document.createElement('input');
		document.body.appendChild(input);

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
			install: mockInstall,
		});

		ctrl.start();
		updater.updateState.value = { status: 'ready', version: '0.9.245' };
		await flush();

		expect(fakeToast.toast).toHaveBeenCalledTimes(1);
		jest.advanceTimersByTime(2_000);
		expect(fakeToast.calls[0].title).toBe('Installing v0.9.245 in 3s…');

		// User starts typing mid-countdown
		input.focus();
		input.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'x', bubbles: true }),
		);
		jest.advanceTimersByTime(1_000);

		expect(fakeToast.calls[0].dismissed).toBe(true);
		jest.advanceTimersByTime(5_000);
		expect(mockInstall).not.toHaveBeenCalled();

		// User blurs -> countdown restarts from 5s and installs
		input.blur();
		input.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
		await flush();

		expect(fakeToast.toast).toHaveBeenCalledTimes(2);
		expect(fakeToast.calls[1].title).toBe('Installing v0.9.245 in 5s…');

		jest.advanceTimersByTime(5_000);
		await flush();
		expect(mockInstall).toHaveBeenCalledTimes(1);
		ctrl.stop();
	});

	it('completes full lifecycle: requestAutoUpdateCheck -> check -> download -> ready -> 5s countdown -> install -> relaunch', async () => {
		const { updater, autoUpdate } = loadModules();
		const pusher = createFakePusher();
		const fakeToast = createFakeToast();
		const fakeUpdate = {
			version: '0.9.245',
			download: jest.fn().mockResolvedValue(undefined),
			install: jest.fn().mockResolvedValue(undefined),
			close: jest.fn().mockResolvedValue(undefined),
		};
		mockCheck.mockResolvedValue(fakeUpdate);
		updater.setAutoUpdateEnabled(true);

		const ctrl = autoUpdate.createDesktopAutoUpdateController({
			isDesktop: () => true,
			getVersion: async () => '0.9.244',
			usePusher: pusher.api,
			useToast: fakeToast.api,
		});

		ctrl.start();
		await updater.requestAutoUpdateCheck();
		await flush();

		expect(mockCheck).toHaveBeenCalledTimes(1);
		expect(fakeUpdate.download).toHaveBeenCalledTimes(1);
		expect(updater.updateState.value).toEqual({
			status: 'ready',
			version: '0.9.245',
		});
		expect(fakeToast.toast).toHaveBeenCalledTimes(1);

		await jest.advanceTimersByTimeAsync(5_000);
		await flush();

		expect(mockInvoke).toHaveBeenCalledWith('mark_update_relaunch');
		expect(fakeUpdate.install).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledWith('relaunch_after_update');
		ctrl.stop();
	});
});
