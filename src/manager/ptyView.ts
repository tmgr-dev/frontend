import { desktopPlatform, type DesktopPlatform } from '@/utils/desktop';
import type { RoomInfo } from './types';

export type RoomViewMode = 'chat' | 'pty';

export interface PtyKeyEventLike {
	key: string;
	code?: string;
	metaKey?: boolean;
	ctrlKey?: boolean;
	altKey?: boolean;
	shiftKey?: boolean;
}

export const canShowLocalPty = (info: RoomInfo | undefined): boolean =>
	Boolean(
		info &&
		info.room.kind === 'session' &&
		info.local === true &&
		info.state !== 'exited' &&
		info.room.session,
	);

export const canShowPty = (info: RoomInfo | undefined): boolean =>
	Boolean(
		info &&
		info.room.kind === 'session' &&
		info.state !== 'exited' &&
		info.room.session &&
		(info.local === true || info.can_pty === true),
	);

export const isMacPlatform = (
	platform: DesktopPlatform | null = desktopPlatform(),
): boolean => platform === 'macos';

export const ptyShortcutLabel = (
	platform: DesktopPlatform | null = desktopPlatform(),
): string => (isMacPlatform(platform) ? 'Cmd+Shift+T' : 'Ctrl+Alt+Shift+T');

export const isPtyToggleShortcut = (
	e: PtyKeyEventLike,
	mac: boolean = isMacPlatform(),
): boolean => {
	if (!e.shiftKey) return false;
	const isT = e.code === 'KeyT' || e.key.toLowerCase() === 't';
	if (!isT) return false;
	if (mac) {
		return Boolean(e.metaKey) && !e.ctrlKey && !e.altKey;
	}
	return Boolean(e.ctrlKey) && Boolean(e.altKey) && !e.metaKey;
};
