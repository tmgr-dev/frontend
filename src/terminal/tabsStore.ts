import {
	createLayout,
	deserializeLayout,
	leaves,
	retainSessions,
	type Layout,
} from './layout';

export interface Tab {
	id: string;
	layout: Layout;
}

export interface TabsState {
	tabs: Tab[];
	active: string | null;
	seq: number;
}

export interface StorageLike {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
}

export const TABS_KEY = 'terminal.tabs.v1';

export const emptyTabs = (): TabsState => ({ tabs: [], active: null, seq: 0 });

export const newTab = (
	state: TabsState,
	session: string | null,
	machine?: string,
): TabsState => {
	const seq = state.seq + 1;
	const id = `t${seq}`;
	return {
		tabs: [...state.tabs, { id, layout: createLayout(session, machine) }],
		active: id,
		seq,
	};
};

const defaultStorage = (): StorageLike | null => {
	try {
		return globalThis.localStorage ?? null;
	} catch {
		return null;
	}
};

export const saveTabs = (
	state: TabsState,
	storage: StorageLike | null = defaultStorage(),
): void => {
	try {
		storage?.setItem(TABS_KEY, JSON.stringify(state));
	} catch {
		/* storage unavailable: tabs last until the window closes */
	}
};

export const restoreTabs = (
	raw: unknown,
	alive: Iterable<string>,
): TabsState => {
	const live = new Set(alive);
	if (typeof raw !== 'object' || raw === null) return emptyTabs();
	const { tabs: storedTabs, active, seq } = raw as Record<string, unknown>;
	if (!Array.isArray(storedTabs)) return emptyTabs();
	const tabs: Tab[] = [];
	for (const entry of storedTabs) {
		const id = (entry as { id?: unknown } | null)?.id;
		const layout = deserializeLayout(
			(entry as { layout?: unknown } | null)?.layout,
		);
		if (typeof id !== 'string' || !layout || tabs.some((t) => t.id === id)) {
			continue;
		}
		const restored = retainSessions(layout, live);
		if (leaves(restored.root).some((leaf) => leaf.session)) {
			tabs.push({ id, layout: restored });
		}
	}
	const maxSeq = tabs.reduce(
		(max, tab) => Math.max(max, Number(tab.id.slice(1)) || 0),
		0,
	);
	return {
		tabs,
		active: tabs.some((t) => t.id === active)
			? (active as string)
			: (tabs[0]?.id ?? null),
		seq: Math.max(maxSeq, typeof seq === 'number' && seq >= 0 ? seq : 0),
	};
};

export const loadTabs = (
	alive: Iterable<string>,
	storage: StorageLike | null = defaultStorage(),
): TabsState => {
	try {
		const text = storage?.getItem(TABS_KEY);
		return text ? restoreTabs(JSON.parse(text), alive) : emptyTabs();
	} catch {
		return emptyTabs();
	}
};

export const droppedUnsettledRemotes = (
	alive: Iterable<string>,
	settled: (machine: string) => boolean,
	storage: StorageLike | null = defaultStorage(),
): boolean => {
	try {
		const text = storage?.getItem(TABS_KEY);
		if (!text) return false;
		const raw = JSON.parse(text) as { tabs?: unknown };
		if (!Array.isArray(raw.tabs)) return false;
		const live = new Set(alive);
		return raw.tabs.some((entry) => {
			const layout = deserializeLayout(
				(entry as { layout?: unknown } | null)?.layout,
			);
			return (
				layout !== null &&
				leaves(layout.root).some(
					(leaf) =>
						leaf.session &&
						leaf.machine &&
						!live.has(leaf.session) &&
						!settled(leaf.machine),
				)
			);
		});
	} catch {
		return false;
	}
};
