import type { RoomInfo } from './types';

export type CollapseStorage = Pick<Storage, 'getItem' | 'setItem'>;

const STORAGE_KEY = 'tmgr.manager.collapsedMachines';
const GROUP_KEY = 'tmgr.manager.groupByMachine';
const CLOSED_KEY = 'tmgr.manager.expandedClosed';
const ACTIVE_COLLAPSED_KEY = 'tmgr.manager.collapsedActive';
const PINNED_ROOMS_KEY = 'tmgr.manager.pinnedRooms';
const PLUGIN_COLLAPSED_KEY = 'tmgr.manager.collapsedPluginProviders';

export const parseCollapsed = (raw: string | null | undefined): string[] => {
	if (!raw) return [];
	try {
		const value: unknown = JSON.parse(raw);
		if (!Array.isArray(value)) return [];
		return [
			...new Set(value.filter((v): v is string => typeof v === 'string')),
		];
	} catch {
		return [];
	}
};

export const toggleCollapsed = (ids: string[], machine: string): string[] =>
	ids.includes(machine)
		? ids.filter((id) => id !== machine)
		: [...ids, machine];

export const hiddenCount = (rooms: RoomInfo[]): number =>
	rooms.filter((r) => r.room.kind !== 'manager').length;

const defaultStorage = (): CollapseStorage | null => {
	try {
		return localStorage;
	} catch {
		return null;
	}
};

export const loadCollapsed = (
	storage: CollapseStorage | null = defaultStorage(),
): string[] => {
	try {
		return parseCollapsed(storage?.getItem(STORAGE_KEY));
	} catch {
		return [];
	}
};

export const saveCollapsed = (
	ids: string[],
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(STORAGE_KEY, JSON.stringify(ids));
	} catch {
		return;
	}
};

export const loadExpandedClosed = (
	storage: CollapseStorage | null = defaultStorage(),
): string[] => {
	try {
		return parseCollapsed(storage?.getItem(CLOSED_KEY));
	} catch {
		return [];
	}
};

export const saveExpandedClosed = (
	ids: string[],
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(CLOSED_KEY, JSON.stringify(ids));
	} catch {
		return;
	}
};

export const loadCollapsedActive = (
	storage: CollapseStorage | null = defaultStorage(),
): string[] => {
	try {
		return parseCollapsed(storage?.getItem(ACTIVE_COLLAPSED_KEY));
	} catch {
		return [];
	}
};

export const saveCollapsedActive = (
	ids: string[],
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(ACTIVE_COLLAPSED_KEY, JSON.stringify(ids));
	} catch {
		return;
	}
};

export const loadPinnedRooms = (
	storage: CollapseStorage | null = defaultStorage(),
): string[] => {
	try {
		return parseCollapsed(storage?.getItem(PINNED_ROOMS_KEY));
	} catch {
		return [];
	}
};

export const savePinnedRooms = (
	keys: string[],
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(PINNED_ROOMS_KEY, JSON.stringify(keys));
	} catch {
		return;
	}
};

export const loadCollapsedPlugins = (
	storage: CollapseStorage | null = defaultStorage(),
): string[] => {
	try {
		return parseCollapsed(storage?.getItem(PLUGIN_COLLAPSED_KEY));
	} catch {
		return [];
	}
};

export const saveCollapsedPlugins = (
	ids: string[],
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(PLUGIN_COLLAPSED_KEY, JSON.stringify(ids));
	} catch {
		return;
	}
};

export const loadGroupByMachine = (
	storage: CollapseStorage | null = defaultStorage(),
): boolean => {
	try {
		return storage?.getItem(GROUP_KEY) !== 'off';
	} catch {
		return true;
	}
};

export const saveGroupByMachine = (
	grouped: boolean,
	storage: CollapseStorage | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(GROUP_KEY, grouped ? 'on' : 'off');
	} catch {
		return;
	}
};
