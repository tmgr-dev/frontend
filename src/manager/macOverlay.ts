import {
	desktopPlatform,
	isDesktopApp,
	type DesktopPlatform,
} from '@/utils/desktop';

export const MAC_OVERLAY_CLASS = 'mac-overlay';

export interface MacOverlayEnv {
	desktop?: boolean;
	platform?: DesktopPlatform | null;
	root?: Pick<Element, 'classList'> | null;
}

export function applyMacOverlayClass(env: MacOverlayEnv = {}): boolean {
	const desktop = env.desktop ?? isDesktopApp();
	const platform =
		env.platform !== undefined ? env.platform : desktopPlatform();
	const root =
		env.root !== undefined
			? env.root
			: typeof document === 'undefined'
				? null
				: document.documentElement;
	const active = desktop && platform === 'macos';
	root?.classList.toggle(MAC_OVERLAY_CLASS, active);
	return active;
}
