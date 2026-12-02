const check = jest.fn();
const invoke = jest.fn();
const logError = jest.fn();
const logWarn = jest.fn();

jest.mock('@tauri-apps/plugin-updater', () => ({ check }));
jest.mock('@tauri-apps/plugin-log', () => ({
	error: (...args: unknown[]) => logError(...args),
	warn: (...args: unknown[]) => logWarn(...args),
}));
jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => invoke(...args),
}));

const fakeUpdate = (version: string) => ({
	version,
	download: jest.fn().mockResolvedValue(undefined),
	close: jest.fn().mockResolvedValue(undefined),
	install: jest.fn().mockResolvedValue(undefined),
});

const load = () => {
	let mod!: typeof import('../desktopUpdater');
	jest.isolateModules(() => {
		mod = require('../desktopUpdater');
	});
	return mod;
};

beforeEach(() => {
	check.mockReset();
	invoke.mockReset();
	invoke.mockResolvedValue(undefined);
	logError.mockReset();
	logWarn.mockReset();
});

const deferred = <T>() => {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((r) => {
		resolve = r;
	});
	return { promise, resolve };
};

const callOrder = (command: string) =>
	invoke.mock.invocationCallOrder[
		invoke.mock.calls.findIndex(([name]) => name === command)
	];

it('stays idle when no update is published', async () => {
	check.mockResolvedValue(null);
	const { checkForUpdate, updateState } = load();

	await checkForUpdate();

	expect(updateState.value).toEqual({ status: 'idle', version: '' });
});

it('downloads a found update in the background and marks it ready', async () => {
	const update = fakeUpdate('0.1.1');
	check.mockResolvedValue(update);
	const { checkForUpdate, updateState } = load();

	await checkForUpdate();

	expect(update.download).toHaveBeenCalledTimes(1);
	expect(updateState.value).toEqual({ status: 'ready', version: '0.1.1' });
});

it('does not download the same version twice', async () => {
	const update = fakeUpdate('0.1.1');
	const again = fakeUpdate('0.1.1');
	check.mockResolvedValueOnce(update).mockResolvedValueOnce(again);
	const { checkForUpdate } = load();

	await checkForUpdate();
	await checkForUpdate();

	expect(check).toHaveBeenCalledTimes(2);
	expect(update.download).toHaveBeenCalledTimes(1);
	expect(again.download).not.toHaveBeenCalled();
});

it('replaces a pending update with a newer one', async () => {
	const old = fakeUpdate('0.1.1');
	const newer = fakeUpdate('0.1.2');
	check.mockResolvedValueOnce(old).mockResolvedValueOnce(newer);
	const { checkForUpdate, installUpdate, updateState } = load();

	await checkForUpdate();
	await checkForUpdate();

	expect(newer.download).toHaveBeenCalledTimes(1);
	expect(updateState.value).toEqual({ status: 'ready', version: '0.1.2' });
	await installUpdate();
	expect(newer.install).toHaveBeenCalledTimes(1);
	expect(old.install).not.toHaveBeenCalled();
});

it('re-checks on install and installs the newest version', async () => {
	const old = fakeUpdate('0.1.1');
	const newer = fakeUpdate('0.1.2');
	check.mockResolvedValueOnce(old).mockResolvedValueOnce(newer);
	const { checkForUpdate, installUpdate, updateState } = load();
	await checkForUpdate();

	await installUpdate();

	expect(newer.download).toHaveBeenCalledTimes(1);
	expect(newer.install).toHaveBeenCalledTimes(1);
	expect(old.install).not.toHaveBeenCalled();
	expect(updateState.value).toEqual({ status: 'installing', version: '0.1.2' });
});

it('installs the pending update when the re-check fails', async () => {
	const old = fakeUpdate('0.1.1');
	check.mockResolvedValueOnce(old).mockRejectedValueOnce(new Error('offline'));
	const { checkForUpdate, installUpdate } = load();
	await checkForUpdate();

	await installUpdate();

	expect(old.install).toHaveBeenCalledTimes(1);
	expect(invoke).toHaveBeenCalledWith('relaunch_after_update');
});

it('goes idle and downloads afresh when relaunch fails after a successful install', async () => {
	const old = fakeUpdate('0.1.1');
	const fresh = fakeUpdate('0.1.1');
	check
		.mockResolvedValueOnce(old)
		.mockResolvedValueOnce(old)
		.mockResolvedValueOnce(fresh);
	invoke.mockImplementation(async (command: string) => {
		if (command === 'relaunch_after_update') throw new Error('nope');
	});
	const { checkForUpdate, installUpdate, updateState } = load();
	await checkForUpdate();

	await installUpdate();
	expect(updateState.value.status).toBe('idle');
	await checkForUpdate();

	expect(fresh.download).toHaveBeenCalledTimes(1);
	expect(updateState.value).toEqual({ status: 'ready', version: '0.1.1' });
});

it('skips periodic checks while installing', async () => {
	const old = fakeUpdate('0.1.1');
	const found = deferred<ReturnType<typeof fakeUpdate> | null>();
	check.mockResolvedValueOnce(old).mockReturnValueOnce(found.promise);
	const { checkForUpdate, installUpdate } = load();
	await checkForUpdate();

	const install = installUpdate();
	await checkForUpdate();
	found.resolve(null);
	await install;

	expect(check).toHaveBeenCalledTimes(2);
});

it('swallows network errors and stays idle', async () => {
	check.mockRejectedValue(new Error('offline'));
	const { checkForUpdate, updateState } = load();

	await expect(checkForUpdate()).resolves.toBeUndefined();
	expect(updateState.value.status).toBe('idle');
	expect(logWarn).toHaveBeenCalledWith(
		'[updater] background check failed: offline',
	);
});

it('marks the relaunch, installs the update, then relaunches', async () => {
	const update = fakeUpdate('0.1.1');
	check.mockResolvedValue(update);
	const { checkForUpdate, installUpdate, updateState } = load();
	await checkForUpdate();

	await installUpdate();

	expect(update.install).toHaveBeenCalledTimes(1);
	expect(invoke.mock.calls).toEqual([
		['mark_update_relaunch'],
		['relaunch_after_update'],
	]);
	const installOrder = update.install.mock.invocationCallOrder[0];
	expect(callOrder('mark_update_relaunch')).toBeLessThan(installOrder);
	expect(callOrder('relaunch_after_update')).toBeGreaterThan(installOrder);
	expect(updateState.value.status).toBe('installing');
});

it('still installs and relaunches when the relaunch marker fails', async () => {
	const update = fakeUpdate('0.1.1');
	check.mockResolvedValue(update);
	invoke.mockImplementation(async (command: string) => {
		if (command === 'mark_update_relaunch') throw new Error('read-only');
	});
	const { checkForUpdate, installUpdate } = load();
	await checkForUpdate();

	await installUpdate();

	expect(update.install).toHaveBeenCalledTimes(1);
	expect(invoke).toHaveBeenCalledWith('relaunch_after_update');
});

it('returns to ready when installation fails', async () => {
	const update = fakeUpdate('0.1.1');
	update.install.mockRejectedValue(new Error('disk full'));
	check.mockResolvedValue(update);
	const { checkForUpdate, installUpdate, updateState } = load();
	await checkForUpdate();

	await installUpdate();

	expect(invoke).not.toHaveBeenCalledWith('relaunch_after_update');
	expect(updateState.value.status).toBe('ready');
});

describe('checkForUpdateManually', () => {
	it('reports up to date and leaves the state idle', async () => {
		check.mockResolvedValue(null);
		const { checkForUpdateManually, updateState } = load();

		const outcome = await checkForUpdateManually();

		expect(outcome).toEqual({ kind: 'up-to-date' });
		expect(updateState.value).toEqual({ status: 'idle', version: '' });
	});

	it('downloads a found update and reports it available', async () => {
		const update = fakeUpdate('0.1.1');
		check.mockResolvedValue(update);
		const { checkForUpdateManually, updateState } = load();

		const outcome = await checkForUpdateManually();

		expect(update.download).toHaveBeenCalledTimes(1);
		expect(outcome).toEqual({ kind: 'available', version: '0.1.1' });
		expect(updateState.value).toEqual({ status: 'ready', version: '0.1.1' });
	});

	it('reports the error message, logs it and resets the state on failure', async () => {
		check.mockRejectedValue(
			'Could not fetch a valid release JSON from the remote',
		);
		const { checkForUpdateManually, updateState } = load();

		const outcome = await checkForUpdateManually();

		expect(outcome).toEqual({
			kind: 'error',
			message: 'Could not fetch a valid release JSON from the remote',
		});
		expect(updateState.value).toEqual({ status: 'idle', version: '' });
		expect(logError).toHaveBeenCalledWith(
			'[updater] manual check failed: Could not fetch a valid release JSON from the remote',
		);
	});

	it('passes a plain-string plugin rejection through as the message', async () => {
		check.mockRejectedValue('error sending request for url');
		const { checkForUpdateManually } = load();

		expect(await checkForUpdateManually()).toEqual({
			kind: 'error',
			message: 'error sending request for url',
		});
		expect(logError).toHaveBeenCalledWith(
			'[updater] manual check failed: error sending request for url',
		);
	});

	it('checks again after a failed check', async () => {
		check.mockRejectedValueOnce(new Error('timed out')).mockResolvedValue(null);
		const { checkForUpdateManually } = load();

		await checkForUpdateManually();
		const outcome = await checkForUpdateManually();

		expect(check).toHaveBeenCalledTimes(2);
		expect(outcome).toEqual({ kind: 'up-to-date' });
	});

	it('shares one check between concurrent clicks when up to date', async () => {
		check.mockResolvedValue(null);
		const { checkForUpdateManually, updateState } = load();

		const outcomes = await Promise.all([
			checkForUpdateManually(),
			checkForUpdateManually(),
		]);

		expect(check).toHaveBeenCalledTimes(1);
		expect(outcomes).toEqual([{ kind: 'up-to-date' }, { kind: 'up-to-date' }]);
		expect(updateState.value).toEqual({ status: 'idle', version: '' });
	});

	it('shares one check between concurrent clicks when an update exists', async () => {
		const update = fakeUpdate('0.1.1');
		check.mockResolvedValue(update);
		const { checkForUpdateManually } = load();

		const outcomes = await Promise.all([
			checkForUpdateManually(),
			checkForUpdateManually(),
		]);

		expect(check).toHaveBeenCalledTimes(1);
		expect(update.download).toHaveBeenCalledTimes(1);
		expect(outcomes).toEqual([
			{ kind: 'available', version: '0.1.1' },
			{ kind: 'available', version: '0.1.1' },
		]);
	});

	it('joins a background check that is already running', async () => {
		const found = deferred<ReturnType<typeof fakeUpdate> | null>();
		check.mockReturnValue(found.promise);
		const { checkForUpdate, checkForUpdateManually, updateState } = load();

		const auto = checkForUpdate();
		const manual = checkForUpdateManually();
		expect(updateState.value.status).toBe('checking');
		found.resolve(fakeUpdate('0.1.1'));
		await auto;

		expect(await manual).toEqual({ kind: 'available', version: '0.1.1' });
		expect(check).toHaveBeenCalledTimes(1);
		expect(updateState.value).toEqual({ status: 'ready', version: '0.1.1' });
	});

	it('gives a click that joined a failing background check the real error', async () => {
		let fail!: (reason: unknown) => void;
		check.mockReturnValue(
			new Promise((_, reject) => {
				fail = reject;
			}),
		);
		const { checkForUpdate, checkForUpdateManually, updateState } = load();

		const auto = checkForUpdate();
		const manual = checkForUpdateManually();
		fail(new Error('Could not fetch a valid release JSON from the remote'));
		await auto;

		expect(await manual).toEqual({
			kind: 'error',
			message: 'Could not fetch a valid release JSON from the remote',
		});
		expect(check).toHaveBeenCalledTimes(1);
		expect(updateState.value).toEqual({ status: 'idle', version: '' });
		expect(logError).toHaveBeenCalledWith(
			'[updater] manual check failed: Could not fetch a valid release JSON from the remote',
		);
	});

	it('gives every concurrent click the same error from one failed check', async () => {
		check.mockRejectedValue(new Error('signature verification failed'));
		const { checkForUpdateManually, updateState } = load();

		const outcomes = await Promise.all([
			checkForUpdateManually(),
			checkForUpdateManually(),
		]);

		expect(check).toHaveBeenCalledTimes(1);
		expect(outcomes).toEqual([
			{ kind: 'error', message: 'signature verification failed' },
			{ kind: 'error', message: 'signature verification failed' },
		]);
		expect(updateState.value).toEqual({ status: 'idle', version: '' });
	});

	it('checks afresh when clicked after a failed background check', async () => {
		check.mockRejectedValueOnce(new Error('offline')).mockResolvedValue(null);
		const { checkForUpdate, checkForUpdateManually } = load();

		await checkForUpdate();
		const outcome = await checkForUpdateManually();

		expect(check).toHaveBeenCalledTimes(2);
		expect(outcome).toEqual({ kind: 'up-to-date' });
	});

	it('shows checking for overlapping clicks, then ready once the update is in', async () => {
		const found = deferred<ReturnType<typeof fakeUpdate> | null>();
		check.mockReturnValue(found.promise);
		const { checkForUpdateManually, updateState } = load();

		const first = checkForUpdateManually();
		const second = checkForUpdateManually();
		expect(updateState.value.status).toBe('checking');
		found.resolve(fakeUpdate('0.1.1'));
		await Promise.all([first, second]);

		expect(updateState.value).toEqual({ status: 'ready', version: '0.1.1' });
	});

	it('reports the already-downloaded update without checking again', async () => {
		const update = fakeUpdate('0.1.1');
		check.mockResolvedValue(update);
		const { checkForUpdate, checkForUpdateManually } = load();
		await checkForUpdate();

		const outcome = await checkForUpdateManually();

		expect(check).toHaveBeenCalledTimes(1);
		expect(outcome).toEqual({ kind: 'available', version: '0.1.1' });
	});
});

describe('auto-update opt-in, cooldown, wake checks, and release push', () => {
	const createMemoryStorage = () => {
		const map = new Map<string, string>();
		return {
			getItem: (k: string) => map.get(k) ?? null,
			setItem: (k: string, v: string) => {
				map.set(k, v);
			},
			removeItem: (k: string) => {
				map.delete(k);
			},
		};
	};

	beforeEach(() => {
		jest.useFakeTimers();
		jest.setSystemTime(new Date('2026-12-02T12:00:00Z'));
		(globalThis as any).localStorage = createMemoryStorage();
	});

	afterEach(() => {
		jest.useRealTimers();
		delete (globalThis as any).localStorage;
		delete (globalThis as any).window;
	});

	it('defaults autoUpdateEnabled to false and persists changes under tmgr.desktop.autoUpdate', () => {
		const mod1 = load();
		expect(mod1.autoUpdateEnabled.value).toBe(false);

		mod1.setAutoUpdateEnabled(true);
		expect(mod1.autoUpdateEnabled.value).toBe(true);
		expect(localStorage.getItem(mod1.AUTO_UPDATE_STORAGE_KEY)).toBe('true');

		const mod2 = load();
		expect(mod2.autoUpdateEnabled.value).toBe(true);

		mod2.setAutoUpdateEnabled(false);
		expect(localStorage.getItem(mod2.AUTO_UPDATE_STORAGE_KEY)).toBe('false');
	});

	it('enforces a 5-minute cooldown on automatic checks while manual checks bypass it', async () => {
		check.mockResolvedValue(null);
		const {
			AUTO_CHECK_COOLDOWN_MS,
			checkForUpdateManually,
			requestAutoUpdateCheck,
		} = load();

		await requestAutoUpdateCheck();
		await requestAutoUpdateCheck();
		expect(check).toHaveBeenCalledTimes(1);

		jest.advanceTimersByTime(AUTO_CHECK_COOLDOWN_MS - 1_000);
		await requestAutoUpdateCheck();
		expect(check).toHaveBeenCalledTimes(1);

		// Manual check bypasses cooldown
		await checkForUpdateManually();
		expect(check).toHaveBeenCalledTimes(2);

		// Auto check respects cooldown after manual check too
		await requestAutoUpdateCheck();
		expect(check).toHaveBeenCalledTimes(2);

		jest.advanceTimersByTime(AUTO_CHECK_COOLDOWN_MS);
		await requestAutoUpdateCheck();
		expect(check).toHaveBeenCalledTimes(3);
	});

	it('runs 1h passive checks with 0-3m jitter and wake checks after 15m when enabled', async () => {
		check.mockResolvedValue(null);
		const listeners = new Map<string, Set<() => void>>();
		(globalThis as any).window = {
			addEventListener: (ev: string, fn: () => void) => {
				if (!listeners.has(ev)) listeners.set(ev, new Set());
				listeners.get(ev)!.add(fn);
			},
			removeEventListener: (ev: string, fn: () => void) => {
				listeners.get(ev)?.delete(fn);
			},
		};
		const randomSpy = jest.spyOn(Math, 'random').mockReturnValue(0.5);

		const {
			AUTO_CHECK_INTERVAL_MS,
			AUTO_CHECK_JITTER_MS,
			WAKE_CHECK_MIN_ELAPSED_MS,
			setAutoUpdateEnabled,
			startUpdateChecks,
			stopUpdateChecks,
		} = load();

		setAutoUpdateEnabled(true);
		startUpdateChecks(1_000);

		// Initial delay
		await jest.advanceTimersByTimeAsync(1_000);
		expect(check).toHaveBeenCalledTimes(1);

		// Focus before 15 min -> ignored
		await jest.advanceTimersByTimeAsync(10 * 60 * 1000);
		listeners.get('focus')?.forEach((fn) => fn());
		await Promise.resolve();
		await Promise.resolve();
		expect(check).toHaveBeenCalledTimes(1);

		// Focus after >= 15 min -> triggers check
		await jest.advanceTimersByTimeAsync(5 * 60 * 1000);
		listeners.get('focus')?.forEach((fn) => fn());
		await Promise.resolve();
		await Promise.resolve();
		expect(check).toHaveBeenCalledTimes(2);

		// Advance 1h + jitter (0.5 * 3m = 1.5m)
		await jest.advanceTimersByTimeAsync(
			AUTO_CHECK_INTERVAL_MS + Math.floor(0.5 * AUTO_CHECK_JITTER_MS),
		);
		expect(check).toHaveBeenCalledTimes(3);

		// Cleanup removes listeners and stops timers
		stopUpdateChecks();
		expect(listeners.get('focus')?.size ?? 0).toBe(0);
		expect(listeners.get('online')?.size ?? 0).toBe(0);

		await jest.advanceTimersByTimeAsync(
			WAKE_CHECK_MIN_ELAPSED_MS + AUTO_CHECK_INTERVAL_MS,
		);
		expect(check).toHaveBeenCalledTimes(3);

		randomSpy.mockRestore();
	});

	it('handles Pusher desktop.release.published with zero-trust version check and cooldown', async () => {
		check.mockResolvedValue(null);
		const {
			AUTO_CHECK_COOLDOWN_MS,
			handleDesktopReleasePublished,
			setAutoUpdateEnabled,
		} = load();

		// Disabled -> ignored
		await handleDesktopReleasePublished({ version: '0.9.245' }, '0.9.244');
		expect(check).not.toHaveBeenCalled();

		setAutoUpdateEnabled(true);

		// Same version -> ignored (with or without leading v)
		await handleDesktopReleasePublished({ version: 'v0.9.244' }, '0.9.244');
		expect(check).not.toHaveBeenCalled();

		// Missing version -> ignored
		await handleDesktopReleasePublished({}, '0.9.244');
		expect(check).not.toHaveBeenCalled();

		// Newer version -> triggers Tauri check()
		await handleDesktopReleasePublished(
			{ version: '0.9.245', url: 'https://evil.example.com' } as any,
			'0.9.244',
		);
		expect(check).toHaveBeenCalledTimes(1);

		// Repeated push within 5-min cooldown -> deduped
		await handleDesktopReleasePublished({ version: '0.9.246' }, '0.9.244');
		expect(check).toHaveBeenCalledTimes(1);

		jest.advanceTimersByTime(AUTO_CHECK_COOLDOWN_MS);
		await handleDesktopReleasePublished({ version: '0.9.246' }, '0.9.244');
		expect(check).toHaveBeenCalledTimes(2);
	});
});
