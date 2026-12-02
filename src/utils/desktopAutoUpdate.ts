import { ToastAction, useToast } from '@/components/ui/toast';
import { usePusher } from '@/composable/usePusher';
import { t } from '@/i18n';
import { talkMode } from '@/manager/stt/talkMode';
import { isDesktopApp } from '@/utils/desktop';
import {
	autoUpdateEnabled,
	handleDesktopReleasePublished,
	installUpdate,
	updateState,
} from '@/utils/desktopUpdater';
import { h, watch, type WatchStopHandle } from 'vue';

export const AUTO_RESTART_COUNTDOWN_SECONDS = 5;
export const BUSY_TYPING_WINDOW_MS = 10_000;
export const BUSY_RECHECK_INTERVAL_MS = 2_000;
export const DESKTOP_RELEASES_CHANNEL = 'desktop-releases';

export const isEditableElement = (el: Element | null | undefined): boolean => {
	if (!el) return false;
	const tag = el.tagName?.toUpperCase();
	if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
	if ((el as HTMLElement).isContentEditable) return true;
	return typeof el.closest === 'function'
		? Boolean(el.closest('[contenteditable="true"]'))
		: false;
};

export interface DesktopAutoUpdateDeps {
	isDesktop?: () => boolean;
	getVersion?: () => Promise<string>;
	install?: () => Promise<void>;
	usePusher?: typeof usePusher;
	useToast?: typeof useToast;
	isTalkModeActive?: () => boolean;
	now?: () => number;
	doc?: Document | null;
}

export function createDesktopAutoUpdateController(
	deps: DesktopAutoUpdateDeps = {},
) {
	const checkDesktop = deps.isDesktop ?? isDesktopApp;
	const readVersion =
		deps.getVersion ??
		(async () => {
			try {
				const { getVersion } = await import('@tauri-apps/api/app');
				return await getVersion();
			} catch {
				return '';
			}
		});
	const runInstall = deps.install ?? installUpdate;
	const pusher = (deps.usePusher ?? usePusher)();
	const { toast } = (deps.useToast ?? useToast)();
	const isTalkModeActive =
		deps.isTalkModeActive ??
		(() =>
			(talkMode.state.active && !talkMode.state.standby) ||
			talkMode.state.pttActive);
	const now = deps.now ?? (() => Date.now());
	const doc =
		deps.doc !== undefined
			? deps.doc
			: typeof document !== 'undefined'
				? document
				: null;

	let disposed = false;
	let pusherSubId = '';
	let lastInputAt = 0;
	let inputListenersAttached = false;
	let postponedVersion: string | null = null;
	let busyRecheckTimer: ReturnType<typeof setInterval> | null = null;
	let countdownTimer: ReturnType<typeof setInterval> | null = null;
	let activeToast: {
		id: string;
		dismiss: () => void;
		update: (props: any) => void;
	} | null = null;
	let activeToastVersion = '';
	let stopAutoUpdateWatch: WatchStopHandle | null = null;
	let stopUpdateStateWatch: WatchStopHandle | null = null;

	const onUserInput = () => {
		lastInputAt = now();
	};

	const onFocusOut = () => {
		if (!disposed && busyRecheckTimer !== null) {
			evaluateReadyUpdate();
		}
	};

	const attachInputListeners = () => {
		if (inputListenersAttached || !doc) return;
		doc.addEventListener('keydown', onUserInput, {
			capture: true,
			passive: true,
		});
		doc.addEventListener('input', onUserInput, {
			capture: true,
			passive: true,
		});
		doc.addEventListener('focusout', onFocusOut, {
			capture: true,
			passive: true,
		});
		inputListenersAttached = true;
	};

	const detachInputListeners = () => {
		if (!inputListenersAttached || !doc) return;
		doc.removeEventListener('keydown', onUserInput, { capture: true });
		doc.removeEventListener('input', onUserInput, { capture: true });
		doc.removeEventListener('focusout', onFocusOut, { capture: true });
		inputListenersAttached = false;
	};

	const isUserBusy = (): boolean => {
		if (isTalkModeActive()) return true;
		if (!doc) return false;
		const typingRecently =
			lastInputAt > 0 && now() - lastInputAt < BUSY_TYPING_WINDOW_MS;
		return typingRecently && isEditableElement(doc.activeElement);
	};

	const clearBusyRecheck = () => {
		if (busyRecheckTimer !== null) {
			clearInterval(busyRecheckTimer);
			busyRecheckTimer = null;
		}
	};

	const clearCountdown = () => {
		if (countdownTimer !== null) {
			clearInterval(countdownTimer);
			countdownTimer = null;
		}
		if (activeToast) {
			activeToast.dismiss();
			activeToast = null;
		}
		activeToastVersion = '';
	};

	const cancelPendingRestart = () => {
		clearBusyRecheck();
		clearCountdown();
	};

	const subscribeReleaseChannel = () => {
		if (pusherSubId || !checkDesktop() || !autoUpdateEnabled.value) return;
		pusherSubId = pusher.subscribe(DESKTOP_RELEASES_CHANNEL, {
			onDesktopReleasePublished: async (payload) => {
				if (disposed || !autoUpdateEnabled.value) return;
				const currentVersion = await readVersion();
				if (disposed) return;
				await handleDesktopReleasePublished(payload, currentVersion);
			},
		});
	};

	const unsubscribeReleaseChannel = () => {
		if (!pusherSubId) return;
		pusher.unsubscribeHandler(DESKTOP_RELEASES_CHANNEL, pusherSubId);
		pusherSubId = '';
	};

	const countdownTitle = (version: string, seconds: number) =>
		t('desktop.autoUpdate.installingIn', { version, seconds });

	const startCountdown = (version: string) => {
		if (activeToastVersion === version && countdownTimer !== null) return;
		clearBusyRecheck();
		clearCountdown();

		let remaining = AUTO_RESTART_COUNTDOWN_SECONDS;
		activeToastVersion = version;

		const postpone = () => {
			postponedVersion = version;
			clearCountdown();
		};

		activeToast = toast({
			title: countdownTitle(version, remaining),
			action: h(
				ToastAction,
				{
					altText: t('desktop.autoUpdate.postpone'),
					onClick: postpone,
				},
				() => t('desktop.autoUpdate.postpone'),
			),
		});

		countdownTimer = setInterval(() => {
			if (disposed || !autoUpdateEnabled.value) {
				clearCountdown();
				return;
			}
			if (isUserBusy()) {
				clearCountdown();
				scheduleBusyRecheck();
				return;
			}
			remaining -= 1;
			if (remaining <= 0) {
				if (isUserBusy()) {
					clearCountdown();
					scheduleBusyRecheck();
					return;
				}
				clearCountdown();
				void runInstall();
				return;
			}
			activeToast?.update({
				title: countdownTitle(version, remaining),
			});
		}, 1_000);
	};

	const scheduleBusyRecheck = () => {
		if (busyRecheckTimer !== null) return;
		busyRecheckTimer = setInterval(() => {
			if (disposed) {
				clearBusyRecheck();
				return;
			}
			evaluateReadyUpdate();
		}, BUSY_RECHECK_INTERVAL_MS);
	};

	function evaluateReadyUpdate() {
		if (disposed || !checkDesktop() || !autoUpdateEnabled.value) {
			cancelPendingRestart();
			return;
		}
		if (updateState.value.status !== 'ready' || !updateState.value.version) {
			cancelPendingRestart();
			return;
		}
		const version = updateState.value.version;
		if (postponedVersion === version) {
			cancelPendingRestart();
			return;
		}
		if (activeToastVersion === version && countdownTimer !== null) {
			return;
		}
		if (isUserBusy()) {
			scheduleBusyRecheck();
			return;
		}
		startCountdown(version);
	}

	const start = () => {
		if (!checkDesktop()) return;

		stopAutoUpdateWatch = watch(
			autoUpdateEnabled,
			(enabled) => {
				if (enabled) {
					attachInputListeners();
					subscribeReleaseChannel();
					evaluateReadyUpdate();
				} else {
					detachInputListeners();
					unsubscribeReleaseChannel();
					cancelPendingRestart();
				}
			},
			{ immediate: true },
		);

		stopUpdateStateWatch = watch(
			() => `${updateState.value.status}:${updateState.value.version}`,
			() => {
				evaluateReadyUpdate();
			},
			{ immediate: true },
		);
	};

	const stop = () => {
		disposed = true;
		stopAutoUpdateWatch?.();
		stopUpdateStateWatch?.();
		stopAutoUpdateWatch = null;
		stopUpdateStateWatch = null;
		detachInputListeners();
		unsubscribeReleaseChannel();
		cancelPendingRestart();
	};

	return {
		start,
		stop,
		isUserBusy,
	};
}
