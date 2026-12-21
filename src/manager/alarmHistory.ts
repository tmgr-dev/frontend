import {
	managerAlarmsClear,
	managerAlarmsDelete,
	managerAlarmsList,
} from './api';
import { roomKey, type RoomInfo } from './types';

export type AlarmStatus = 'active' | 'accepted' | 'declined' | 'missed';

export interface AlarmHistoryEntry {
	id: string;
	title: string;
	description: string;
	created_at_ms: number;
	session_id?: string;
	session_title?: string;
	status: AlarmStatus;
}

export interface AlarmHistoryBackend {
	list: () => Promise<AlarmHistoryEntry[]>;
	delete: (id: string) => Promise<boolean>;
	clear: () => Promise<number>;
}

const LOCAL_STORAGE_KEY = 'tmgr.manager.alarmsHistory.v1';

export const normalizeAlarmStatus = (raw: unknown): AlarmStatus => {
	const value = typeof raw === 'string' ? raw.trim().toLowerCase() : '';
	if (value === 'accepted' || value === 'acknowledged' || value === 'ack') {
		return 'accepted';
	}
	if (
		value === 'declined' ||
		value === 'rejected' ||
		value === 'cancelled' ||
		value === 'canceled'
	) {
		return 'declined';
	}
	if (
		value === 'missed' ||
		value === 'no_answer' ||
		value === 'timeout' ||
		value === 'timed_out' ||
		value === 'expired' ||
		value === 'failed'
	) {
		return 'missed';
	}
	return 'active';
};

export const normalizeAlarmEntry = (raw: unknown): AlarmHistoryEntry | null => {
	if (!raw || typeof raw !== 'object') return null;
	const rec = raw as Record<string, unknown>;
	const id = typeof rec.id === 'string' ? rec.id.trim() : '';
	if (!id) return null;
	const title = typeof rec.title === 'string' ? rec.title : '';
	const description =
		typeof rec.description === 'string' ? rec.description : '';
	const createdAt =
		typeof rec.created_at_ms === 'number' && Number.isFinite(rec.created_at_ms)
			? rec.created_at_ms
			: 0;
	const sessionId =
		typeof rec.session_id === 'string' && rec.session_id.trim()
			? rec.session_id.trim()
			: undefined;
	const sessionTitle =
		typeof rec.session_title === 'string' && rec.session_title.trim()
			? rec.session_title.trim()
			: undefined;
	return {
		id,
		title,
		description,
		created_at_ms: createdAt,
		...(sessionId ? { session_id: sessionId } : {}),
		...(sessionTitle ? { session_title: sessionTitle } : {}),
		status: normalizeAlarmStatus(rec.status),
	};
};

export const sortAlarmsNewestFirst = (
	items: readonly AlarmHistoryEntry[],
): AlarmHistoryEntry[] =>
	[...items].sort(
		(a, b) =>
			b.created_at_ms - a.created_at_ms ||
			(b.id > a.id ? 1 : b.id < a.id ? -1 : 0),
	);

const hasTauriRuntime = (): boolean =>
	typeof window !== 'undefined' &&
	Boolean(
		(window as unknown as { __TAURI_INTERNALS__?: unknown })
			.__TAURI_INTERNALS__,
	);

const getStorage = (storage?: Storage | null): Storage | null => {
	if (storage !== undefined) return storage;
	try {
		return typeof window !== 'undefined' ? window.localStorage : null;
	} catch {
		return null;
	}
};

export const readLocalAlarms = (
	storage?: Storage | null,
): AlarmHistoryEntry[] => {
	const store = getStorage(storage);
	if (!store) return [];
	try {
		const raw = store.getItem(LOCAL_STORAGE_KEY);
		if (!raw) return [];
		const parsed: unknown = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		const items = parsed
			.map(normalizeAlarmEntry)
			.filter((x): x is AlarmHistoryEntry => x !== null);
		return sortAlarmsNewestFirst(items);
	} catch {
		return [];
	}
};

export const saveLocalAlarms = (
	items: readonly AlarmHistoryEntry[],
	storage?: Storage | null,
): void => {
	const store = getStorage(storage);
	if (!store) return;
	try {
		store.setItem(
			LOCAL_STORAGE_KEY,
			JSON.stringify(sortAlarmsNewestFirst(items)),
		);
	} catch {
		// Ignore quota / private-mode storage failures.
	}
};

const defaultBackend: AlarmHistoryBackend = {
	list: managerAlarmsList,
	delete: managerAlarmsDelete,
	clear: managerAlarmsClear,
};

export const loadAlarmHistory = async (opts?: {
	backend?: AlarmHistoryBackend;
	storage?: Storage | null;
	useBackend?: boolean;
}): Promise<AlarmHistoryEntry[]> => {
	const useBackend = opts?.useBackend ?? hasTauriRuntime();
	const backend = opts?.backend ?? defaultBackend;
	if (useBackend) {
		const raw = await backend.list();
		const normalized = sortAlarmsNewestFirst(
			raw
				.map(normalizeAlarmEntry)
				.filter((x): x is AlarmHistoryEntry => x !== null),
		);
		return normalized;
	}
	return readLocalAlarms(opts?.storage);
};

export const deleteAlarm = async (
	id: string,
	opts?: {
		backend?: AlarmHistoryBackend;
		storage?: Storage | null;
		useBackend?: boolean;
	},
): Promise<AlarmHistoryEntry[]> => {
	const target = id.trim();
	const useBackend = opts?.useBackend ?? hasTauriRuntime();
	const backend = opts?.backend ?? defaultBackend;
	const local = readLocalAlarms(opts?.storage).filter((a) => a.id !== target);
	saveLocalAlarms(local, opts?.storage);
	if (useBackend) {
		await backend.delete(target);
		return loadAlarmHistory(opts);
	}
	return local;
};

export const clearAllAlarms = async (opts?: {
	backend?: AlarmHistoryBackend;
	storage?: Storage | null;
	useBackend?: boolean;
}): Promise<void> => {
	const useBackend = opts?.useBackend ?? hasTauriRuntime();
	const backend = opts?.backend ?? defaultBackend;
	saveLocalAlarms([], opts?.storage);
	if (useBackend) {
		await backend.clear();
	}
};

export const resolveAlarmRoomKey = (
	alarm: Pick<AlarmHistoryEntry, 'session_id'>,
	rooms: readonly RoomInfo[],
): string | null => {
	const sessionId = alarm.session_id?.trim();
	if (!sessionId) return null;
	const hit = rooms.find(
		(info) => info.room.kind === 'session' && info.room.session === sessionId,
	);
	return hit ? roomKey(hit.room) : null;
};

export const resolveAlarmSessionTitle = (
	alarm: Pick<AlarmHistoryEntry, 'session_id' | 'session_title'>,
	rooms: readonly RoomInfo[],
): string => {
	if (alarm.session_title?.trim()) return alarm.session_title.trim();
	const sessionId = alarm.session_id?.trim();
	if (!sessionId) return '';
	const hit = rooms.find(
		(info) => info.room.kind === 'session' && info.room.session === sessionId,
	);
	return hit?.title?.trim() || sessionId;
};
