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
		info.local === true &&
		info.state !== 'exited' &&
		((info.room.kind === 'session' && Boolean(info.room.session)) ||
			(info.room.kind === 'manager' && info.manager_running === true)),
	);

export const canShowPty = (info: RoomInfo | undefined): boolean =>
	Boolean(
		info &&
		info.state !== 'exited' &&
		((info.room.kind === 'session' && Boolean(info.room.session)) ||
			(info.room.kind === 'manager' && info.manager_running === true)) &&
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

const PERMANENT_PTY_CLOSE_REASONS = [
	'exited',
	'forbidden',
	'replaced',
	'not_found',
	'not found',
	'unsupported',
	'revoked',
	'limit',
	'invalid',
] as const;

export const isTransientPtyCloseReason = (reason: string): boolean => {
	const lower = reason.trim().toLowerCase();
	if (!lower) return false;
	if (PERMANENT_PTY_CLOSE_REASONS.some((word) => lower.includes(word))) {
		return false;
	}
	return (
		lower.includes('idle timeout') ||
		lower.includes('disconnect') ||
		lower.includes('connection') ||
		lower.includes('timed out') ||
		lower.includes('timeout') ||
		lower.includes('unreachable')
	);
};
