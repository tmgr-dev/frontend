import type { Update } from '@tauri-apps/plugin-updater';
import { ref } from 'vue';

type UpdateStatus = 'idle' | 'checking' | 'ready' | 'installing';

export const AUTO_UPDATE_STORAGE_KEY = 'tmgr.desktop.autoUpdate';
export const AUTO_CHECK_INTERVAL_MS = 60 * 60 * 1000;
export const AUTO_CHECK_JITTER_MS = 3 * 60 * 1000;
export const AUTO_CHECK_COOLDOWN_MS = 5 * 60 * 1000;
export const WAKE_CHECK_MIN_ELAPSED_MS = 15 * 60 * 1000;

const loadAutoUpdateEnabled = (): boolean => {
	try {
		return (
			typeof localStorage !== 'undefined' &&
			localStorage.getItem(AUTO_UPDATE_STORAGE_KEY) === 'true'
		);
	} catch {
		return false;
	}
};

export const autoUpdateEnabled = ref<boolean>(loadAutoUpdateEnabled());

export const updateState = ref<{ status: UpdateStatus; version: string }>({
	status: 'idle',
	version: '',
});

export type ManualCheckOutcome =
	| { kind: 'up-to-date' }
	| { kind: 'available'; version: string }
	| { kind: 'error'; message: string };

let pending: Update | null = null;
let inFlight: Promise<Update | null> | null = null;
let installing = false;
let lastCheckAt = 0;

let schedulerActive = false;
let schedulerFirstDelayMs = 10_000;
let schedulerFallbackIntervalMs = 6 * 60 * 60 * 1000;
let firstDelayTimer: ReturnType<typeof setTimeout> | null = null;
let periodicTimer: ReturnType<typeof setTimeout> | null = null;
let wakeListenersAttached = false;

const runCheck = async (): Promise<Update | null> => {
	lastCheckAt = Date.now();
	const { check } = await import('@tauri-apps/plugin-updater');
	const update = await check();
	if (!update) return pending;
	if (pending && pending.version === update.version) {
		await update.close().catch(() => {});
		return pending;
	}
	try {
		await update.download();
	} catch (err) {
		await update.close().catch(() => {});
		throw err;
	}
	const previous = pending;
	pending = update;
	updateState.value = {
		status: installing ? 'installing' : 'ready',
		version: update.version,
	};
	await previous?.close?.().catch(() => {});
	return update;
};

// Single-flight: the auto check and every manual click (macOS emits the menu event twice) share one run.
const sharedCheck = (): Promise<Update | null> => {
	if (!inFlight) {
		inFlight = runCheck().finally(() => {
			inFlight = null;
		});
	}
	return inFlight;
};

const failureMessage = (err: unknown): string =>
	err instanceof Error ? err.message : String(err);

const log = async (level: 'error' | 'warn', message: string) => {
	try {
		const plugin = await import('@tauri-apps/plugin-log');
		await plugin[level](message);
	} catch {
		/* logging must never break the update check */
	}
};

export async function checkForUpdate(): Promise<void> {
	if (installing) return;
	try {
		await sharedCheck();
	} catch (err) {
		await log(
			'warn',
			`[updater] background check failed: ${failureMessage(err)}`,
		);
	}
}

export async function checkForUpdateManually(): Promise<ManualCheckOutcome> {
	if (pending) return { kind: 'available', version: pending.version };
	updateState.value = { status: 'checking', version: '' };
	try {
		const update = await sharedCheck();
		if (update) return { kind: 'available', version: update.version };
		updateState.value = { status: 'idle', version: '' };
		return { kind: 'up-to-date' };
	} catch (err) {
		updateState.value = { status: 'idle', version: '' };
		const message = failureMessage(err);
		await log('error', `[updater] manual check failed: ${message}`);
		return { kind: 'error', message };
	}
}

export async function installUpdate(): Promise<void> {
	if (!pending || updateState.value.status !== 'ready') return;
	installing = true;
	let installed = false;
	updateState.value = { ...updateState.value, status: 'installing' };
	try {
		await sharedCheck().catch(() => {});
		const { invoke } = await import('@tauri-apps/api/core');
		await invoke('mark_update_relaunch').catch(() => {});
		await pending!.install();
		installed = true;
		await invoke('relaunch_after_update');
	} catch {
		installing = false;
		if (installed) {
			pending = null;
			updateState.value = { status: 'idle', version: '' };
			return;
		}
		updateState.value = { ...updateState.value, status: 'ready' };
	}
}

const normalizeVersion = (value: unknown): string =>
	typeof value === 'string' ? value.trim().replace(/^v/i, '') : '';

export async function requestAutoUpdateCheck(): Promise<void> {
	if (installing) return;
	if (lastCheckAt > 0 && Date.now() - lastCheckAt < AUTO_CHECK_COOLDOWN_MS) {
		return;
	}
	await checkForUpdate();
}

export async function handleDesktopReleasePublished(
	payload: { version?: string } | null | undefined,
	currentVersion: string,
): Promise<void> {
	if (!autoUpdateEnabled.value) return;
	const incoming = normalizeVersion(payload?.version);
	if (!incoming) return;
	const current = normalizeVersion(currentVersion);
	if (current && incoming === current) return;
	await requestAutoUpdateCheck();
}

const onWakeOrOnline = () => {
	if (!autoUpdateEnabled.value) return;
	if (
		lastCheckAt === 0 ||
		Date.now() - lastCheckAt >= WAKE_CHECK_MIN_ELAPSED_MS
	) {
		void requestAutoUpdateCheck();
	}
};

const attachWakeListeners = () => {
	if (wakeListenersAttached || typeof window === 'undefined') return;
	window.addEventListener('focus', onWakeOrOnline);
	window.addEventListener('online', onWakeOrOnline);
	wakeListenersAttached = true;
};

const detachWakeListeners = () => {
	if (!wakeListenersAttached || typeof window === 'undefined') return;
	window.removeEventListener('focus', onWakeOrOnline);
	window.removeEventListener('online', onWakeOrOnline);
	wakeListenersAttached = false;
};

const clearScheduleTimers = () => {
	if (firstDelayTimer !== null) {
		clearTimeout(firstDelayTimer);
		firstDelayTimer = null;
	}
	if (periodicTimer !== null) {
		clearTimeout(periodicTimer);
		periodicTimer = null;
	}
};

const scheduleNextPeriodicCheck = () => {
	if (!schedulerActive) return;
	const delay = autoUpdateEnabled.value
		? AUTO_CHECK_INTERVAL_MS + Math.floor(Math.random() * AUTO_CHECK_JITTER_MS)
		: schedulerFallbackIntervalMs;
	periodicTimer = setTimeout(() => {
		periodicTimer = null;
		if (!schedulerActive) return;
		if (autoUpdateEnabled.value) {
			void requestAutoUpdateCheck();
		} else {
			void checkForUpdate();
		}
		scheduleNextPeriodicCheck();
	}, delay);
};

const applySchedule = () => {
	clearScheduleTimers();
	if (!schedulerActive) {
		detachWakeListeners();
		return;
	}
	if (autoUpdateEnabled.value) {
		attachWakeListeners();
		firstDelayTimer = setTimeout(() => {
			firstDelayTimer = null;
			if (schedulerActive && autoUpdateEnabled.value) {
				void requestAutoUpdateCheck();
			}
		}, schedulerFirstDelayMs);
	} else {
		detachWakeListeners();
		firstDelayTimer = setTimeout(() => {
			firstDelayTimer = null;
			if (schedulerActive) {
				void checkForUpdate();
			}
		}, schedulerFirstDelayMs);
	}
	scheduleNextPeriodicCheck();
};

export function setAutoUpdateEnabled(enabled: boolean): void {
	autoUpdateEnabled.value = enabled;
	try {
		if (typeof localStorage !== 'undefined') {
			localStorage.setItem(AUTO_UPDATE_STORAGE_KEY, enabled ? 'true' : 'false');
		}
	} catch {
		/* storage may be unavailable in restricted contexts */
	}
	if (schedulerActive) {
		applySchedule();
	}
}

export function startUpdateChecks(
	firstDelayMs = 10_000,
	intervalMs = 6 * 60 * 60 * 1000,
): void {
	schedulerFirstDelayMs = firstDelayMs;
	schedulerFallbackIntervalMs = intervalMs;
	schedulerActive = true;
	applySchedule();
}

export function stopUpdateChecks(): void {
	schedulerActive = false;
	clearScheduleTimers();
	detachWakeListeners();
}
