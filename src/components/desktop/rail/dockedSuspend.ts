import { onBeforeUnmount, watch, type Ref } from 'vue';
import { useRoute } from 'vue-router';
import { activeScreen } from './activeScreen';
import { suspendDocked } from './suspendDocked';

export const RESTORE_DEBOUNCE_MS = 50;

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

const controller = createSuspendController(suspendDocked);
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
