import { desktopPlatform, isDesktopApp } from '@/utils/desktop';

export const CHAT_WINDOW_PREFIX = 'manager-chat-';
export const POPOUT_ROOMS_EVENT = 'manager://popout-rooms';

export interface ManagerChatWindowTarget {
	roomKey: string;
	title?: string | null;
}

export interface PopoutParams {
	roomKey: string | null;
	popout: boolean;
}

interface ClickEventLike {
	button?: number;
	metaKey?: boolean;
	ctrlKey?: boolean;
	altKey?: boolean;
	shiftKey?: boolean;
}

const isMacPlatform = (): boolean => {
	const platform = desktopPlatform();
	if (platform) return platform === 'macos';
	if (typeof navigator === 'undefined') return false;
	return /mac/i.test(navigator.platform || navigator.userAgent || '');
};

export const isPopoutClick = (
	event: ClickEventLike,
	isMac = isMacPlatform(),
): boolean => {
	if (event.button !== undefined && event.button !== 0) return false;
	if (event.altKey || event.shiftKey) return false;
	return isMac
		? Boolean(event.metaKey) && !event.ctrlKey
		: Boolean(event.ctrlKey) && !event.metaKey;
};

const fnv1aHex = (input: string): string => {
	let h1 = 0x811c9dc5;
	let h2 = 0x811c9dc5 ^ 0x9e3779b9;
	for (let i = 0; i < input.length; i += 1) {
		const c = input.charCodeAt(i);
		h1 ^= c;
		h1 = Math.imul(h1, 0x01000193);
		h2 ^= c + i;
		h2 = Math.imul(h2, 0x01000193);
	}
	return (
		(h1 >>> 0).toString(16).padStart(8, '0') +
		(h2 >>> 0).toString(16).padStart(8, '0')
	);
};

export const chatWindowLabel = (roomKey: string): string => {
	const trimmed = roomKey.trim();
	const slug = trimmed
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '')
		.slice(0, 24);
	const hash = fnv1aHex(trimmed);
	return slug
		? `${CHAT_WINDOW_PREFIX}${slug}-${hash}`
		: `${CHAT_WINDOW_PREFIX}${hash}`;
};

export const formatChatWindowTitle = (title?: string | null): string => {
	const clean = (title ?? '').replace(/\s+/g, ' ').trim();
	return clean ? `TMGR \u2014 ${clean}` : 'TMGR \u2014 Manager';
};

export const parsePopoutParams = (
	search = typeof window !== 'undefined' ? window.location.search : '',
): PopoutParams => {
	const params = new URLSearchParams(search);
	const rawRoom = params.get('room')?.trim() ?? '';
	const popoutFlag = params.get('popout');
	return {
		roomKey: rawRoom.length > 0 ? rawRoom : null,
		popout: popoutFlag === '1' || popoutFlag === 'true',
	};
};

export const buildPopoutUrl = (
	roomKey: string,
	baseHref = typeof window !== 'undefined'
		? window.location.href
		: 'http://localhost/manager.html',
): string => {
	const url = new URL('manager.html', baseHref);
	url.searchParams.set('room', roomKey);
	url.searchParams.set('popout', '1');
	return url.toString();
};

export const managerPopoutRooms = async (): Promise<string[]> => {
	if (!isDesktopApp()) return [];
	const { invoke } = await import('@tauri-apps/api/core');
	const keys = await invoke<unknown>('manager_popout_rooms');
	return Array.isArray(keys)
		? keys.filter((k): k is string => typeof k === 'string')
		: [];
};

export const onManagerPopoutRooms = async (
	handler: (roomKeys: string[]) => void,
): Promise<() => void> => {
	if (!isDesktopApp()) return () => undefined;
	const { listen } = await import('@tauri-apps/api/event');
	return listen<unknown>(POPOUT_ROOMS_EVENT, (event) => {
		const payload = event.payload;
		const keys = Array.isArray(payload)
			? payload.filter((k): k is string => typeof k === 'string')
			: [];
		handler(keys);
	});
};

export const bindPopoutRooms = (
	apply: (roomKeys: string[]) => void,
	deps: {
		subscribe?: (handler: (roomKeys: string[]) => void) => Promise<() => void>;
		fetch?: () => Promise<string[]>;
	} = {},
): (() => void) => {
	const subscribe = deps.subscribe ?? onManagerPopoutRooms;
	const fetchRooms = deps.fetch ?? managerPopoutRooms;
	let disposed = false;
	let eventSeq = 0;
	let off: (() => void) | null = null;

	void subscribe((keys) => {
		if (disposed) return;
		eventSeq += 1;
		apply(keys);
	})
		.then((unlisten) => {
			if (disposed) {
				unlisten();
				return;
			}
			off = unlisten;
			const seqBeforeFetch = eventSeq;
			return fetchRooms().then((keys) => {
				if (!disposed && eventSeq === seqBeforeFetch) {
					apply(keys);
				}
			});
		})
		.catch(() => undefined);

	return () => {
		disposed = true;
		off?.();
		off = null;
	};
};

export const openManagerChatWindow = async (
	target: ManagerChatWindowTarget,
): Promise<void> => {
	const roomKey = target.roomKey.trim();
	if (!roomKey) return;
	const title =
		typeof target.title === 'string' && target.title.trim()
			? target.title.trim()
			: null;
	if (isDesktopApp()) {
		const { invoke } = await import('@tauri-apps/api/core');
		await invoke('manager_open_chat_window', { roomKey, title });
		return;
	}
	if (typeof window !== 'undefined') {
		const win = window.open(buildPopoutUrl(roomKey), chatWindowLabel(roomKey));
		win?.focus?.();
	}
};

export const setChatWindowTitle = async (
	title?: string | null,
): Promise<void> => {
	const formatted = formatChatWindowTitle(title);
	if (typeof document !== 'undefined') {
		document.title = formatted;
	}
	if (!isDesktopApp()) return;
	try {
		const { getCurrentWindow } = await import('@tauri-apps/api/window');
		await getCurrentWindow().setTitle(formatted);
	} catch {
		/* native window title is cosmetic */
	}
};
