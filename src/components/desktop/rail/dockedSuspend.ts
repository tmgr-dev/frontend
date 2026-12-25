import { nextTick, onBeforeUnmount, ref, watch, type Ref } from 'vue';
import { useRoute } from 'vue-router';
import { activeScreen } from './activeScreen';
import { suspendDocked } from './suspendDocked';

export const RESTORE_DEBOUNCE_MS = 50;
export const PAINT_FALLBACK_MS = 32;

export const dockedSuspended = ref(false);

const waitForPaint = async (): Promise<void> => {
	await nextTick();
	if (
		typeof requestAnimationFrame !== 'function' ||
		(typeof document !== 'undefined' && document.visibilityState === 'hidden')
	) {
		return;
	}
	await new Promise<void>((resolve) => {
		let done = false;
		const finish = () => {
			if (done) return;
			done = true;
			clearTimeout(timer);
			resolve();
		};
		const timer = setTimeout(finish, PAINT_FALLBACK_MS);
		requestAnimationFrame(() => {
			requestAnimationFrame(finish);
		});
	});
};

export const createDockedSuspendApplier = (
	apply: (on: boolean) => Promise<void> | void,
	suspended: Ref<boolean>,
	waitPaint: () => Promise<void> = waitForPaint,
) => {
	return async (on: boolean): Promise<void> => {
		if (on) {
			suspended.value = true;
			try {
				await waitPaint();
				await apply(true);
			} catch (error) {
				suspended.value = false;
				throw error;
			}
			return;
		}
		try {
			await apply(false);
		} finally {
			suspended.value = false;
		}
	};
};

export const createSuspendController = (
	apply: (on: boolean) => Promise<void> | void,
	restoreDelay = RESTORE_DEBOUNCE_MS,
) => {
	const owners = new Set<string>();
	let applied = false;
	let chain: Promise<void> = Promise.resolve();
	let timer: ReturnType<typeof setTimeout> | undefined;
	const run = (want: boolean) => {
		if (want === applied) return;
		applied = want;
		chain = chain.then(() => apply(want)).catch(() => {});
	};
	const cancel = () => {
		clearTimeout(timer);
		timer = undefined;
	};
	const sync = (immediate = false) => {
		if (owners.size > 0) {
			cancel();
			run(true);
			return;
		}
		if (!applied) return;
		if (immediate || restoreDelay <= 0) {
			cancel();
			run(false);
			return;
		}
		if (timer !== undefined) return;
		timer = setTimeout(() => {
			timer = undefined;
			if (owners.size === 0) run(false);
		}, restoreDelay);
	};
	return {
		acquire(id: string) {
			owners.add(id);
			sync();
		},
		release(id: string) {
			owners.delete(id);
			sync();
		},
		releaseAll() {
			owners.clear();
			sync(true);
		},
		sweep(isOpen: (id: string) => boolean) {
			for (const id of [...owners]) if (!isOpen(id)) owners.delete(id);
			sync();
		},
		size: () => owners.size,
	};
};

export const WATCHDOG_MS = 1000;

const controller = createSuspendController(
	createDockedSuspendApplier(suspendDocked, dockedSuspended),
);
const openRefs = new Map<string, Ref<boolean>>();
let watchdog: ReturnType<typeof setInterval> | undefined;

const stopWatchdog = () => {
	clearInterval(watchdog);
	watchdog = undefined;
};

const tick = () => {
	controller.sweep((id) => openRefs.get(id)?.value === true);
	if (controller.size() === 0) stopWatchdog();
};

const acquire = (id: string) => {
	controller.acquire(id);
	if (!watchdog) watchdog = setInterval(tick, WATCHDOG_MS);
};

const release = (id: string) => {
	controller.release(id);
	if (controller.size() === 0) stopWatchdog();
};

export const holdDockedSuspend = async <T>(
	id: string,
	fn: () => Promise<T>,
): Promise<T> => {
	const held = ref(true);
	openRefs.set(id, held);
	acquire(id);
	try {
		return await fn();
	} finally {
		held.value = false;
		openRefs.delete(id);
		release(id);
	}
};

export const useDockedSuspend = (id: string, open: Ref<boolean>) => {
	const route = useRoute();
	openRefs.set(id, open);
	const close = () => {
		open.value = false;
	};
	watch(
		open,
		(value) => {
			if (value) acquire(id);
			else release(id);
		},
		{ immediate: true },
	);
	watch(() => route.fullPath, close);
	watch(activeScreen, close);
	window.addEventListener('blur', close);
	onBeforeUnmount(() => {
		window.removeEventListener('blur', close);
		openRefs.delete(id);
		release(id);
	});
};
