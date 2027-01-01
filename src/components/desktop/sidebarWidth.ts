import { ref } from 'vue';

export const SHELL_SIDEBAR_WIDTH_KEY = 'tmgr.desktop.sidebarWidth';
export const DEFAULT_SHELL_SIDEBAR_WIDTH = 300;
export const MIN_SHELL_SIDEBAR_WIDTH = 240;
export const MAX_SHELL_SIDEBAR_WIDTH = 440;

export const clampShellSidebarWidth = (px: number): number => {
	if (!Number.isFinite(px)) return DEFAULT_SHELL_SIDEBAR_WIDTH;
	return Math.round(
		Math.min(MAX_SHELL_SIDEBAR_WIDTH, Math.max(MIN_SHELL_SIDEBAR_WIDTH, px)),
	);
};

const readStoredWidth = (): number => {
	try {
		const raw = localStorage.getItem(SHELL_SIDEBAR_WIDTH_KEY);
		if (raw === null || raw.trim() === '') return DEFAULT_SHELL_SIDEBAR_WIDTH;
		const parsed = Number(raw);
		return Number.isFinite(parsed)
			? clampShellSidebarWidth(parsed)
			: DEFAULT_SHELL_SIDEBAR_WIDTH;
	} catch {
		return DEFAULT_SHELL_SIDEBAR_WIDTH;
	}
};

const writeStoredWidth = (px: number): void => {
	try {
		localStorage.setItem(SHELL_SIDEBAR_WIDTH_KEY, String(px));
	} catch {
		return;
	}
};

export const shellSidebarWidth = ref<number>(readStoredWidth());

export const applyShellSidebarWidthCssVar = (
	px: number = shellSidebarWidth.value,
): void => {
	if (typeof document === 'undefined' || !document.documentElement) return;
	document.documentElement.style.setProperty(
		'--shell-sidebar-w',
		`${clampShellSidebarWidth(px)}px`,
	);
};

export const setShellSidebarWidth = (px: number): number => {
	const next = clampShellSidebarWidth(px);
	shellSidebarWidth.value = next;
	writeStoredWidth(next);
	applyShellSidebarWidthCssVar(next);
	return next;
};

export const resetShellSidebarWidth = (): number =>
	setShellSidebarWidth(DEFAULT_SHELL_SIDEBAR_WIDTH);

export const startShellSidebarResize = (e: PointerEvent): void => {
	e.preventDefault();
	const el = e.currentTarget as HTMLElement | null;
	el?.setPointerCapture?.(e.pointerId);
	const startX = e.clientX;
	const startW = shellSidebarWidth.value;
	const onMove = (ev: PointerEvent) => {
		if (ev.buttons === 0) return;
		setShellSidebarWidth(startW + (ev.clientX - startX));
	};
	const onUp = () => {
		window.removeEventListener('pointermove', onMove);
		window.removeEventListener('pointerup', onUp);
		window.removeEventListener('pointercancel', onUp);
		el?.removeEventListener('lostpointercapture', onUp);
	};
	window.addEventListener('pointermove', onMove);
	window.addEventListener('pointerup', onUp);
	window.addEventListener('pointercancel', onUp);
	el?.addEventListener('lostpointercapture', onUp);
};

applyShellSidebarWidthCssVar(shellSidebarWidth.value);
