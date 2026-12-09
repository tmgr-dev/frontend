export const SORT_STORE = 'tmgr.decisions.sort.v1';

export const SORT_KEYS = [
	'default',
	'priority',
	'created',
	'updated',
	'title',
] as const;

export type SortKey = (typeof SORT_KEYS)[number];
export type SortDir = 'asc' | 'desc';

export interface QueueSort {
	key: SortKey;
	dir: SortDir;
}

export const DEFAULT_SORT: QueueSort = { key: 'default', dir: 'asc' };

export const naturalDir = (key: SortKey): SortDir =>
	key === 'created' || key === 'updated' ? 'desc' : 'asc';

export const parseSort = (value: unknown): QueueSort | null => {
	const { key, dir } = (value ?? {}) as { key?: unknown; dir?: unknown };
	if (!(SORT_KEYS as readonly unknown[]).includes(key)) return null;
	const sortKey = key as SortKey;
	return {
		key: sortKey,
		dir: dir === 'asc' || dir === 'desc' ? dir : naturalDir(sortKey),
	};
};
