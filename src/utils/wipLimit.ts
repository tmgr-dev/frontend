/**
 * TM-1135: per-board column settings. A column's WIP limit and its "counts as in progress" flag live on the
 * workspace pivot of its status, so two boards sharing one status keep their own settings.
 */
import type { StatusBoardSettings } from '@/actions/tmgr/statuses';

export const WIP_LIMIT_MIN = 1;
export const WIP_LIMIT_MAX = 999;

interface PivotLike {
	wip_limit?: number | null;
	counts_in_progress?: boolean;
}

export interface BoardStatusLike {
	id?: number;
	type?: string;
	pivot?: PivotLike | null;
}

interface WipColumnLike {
	status?: BoardStatusLike | null;
	taskCount?: number;
	tasks?: unknown[];
}

export interface WipBadge {
	count: number;
	limit: number;
	over: boolean;
	/** The count ignores the board's filters (a separate chip next to the filtered count). */
	unfiltered: boolean;
}

export const columnWipLimit = (
	status: BoardStatusLike | null | undefined,
): number | null => {
	const limit = status?.pivot?.wip_limit;
	return typeof limit === 'number' && limit >= WIP_LIMIT_MIN ? limit : null;
};

/** An active column counts as work in progress unless this board turned it off. */
export const countsAsInProgress = (
	status: BoardStatusLike | null | undefined,
): boolean =>
	status?.type === 'active' && status?.pivot?.counts_in_progress !== false;

/**
 * The `n / limit` badge of a column with a limit. Without filters the column's own count is the whole column;
 * with filters on, the count must come from the unfiltered task counts, and the badge waits until they load.
 */
export const wipBadge = (
	column: WipColumnLike | null | undefined,
	filtered: boolean,
	unfilteredCounts: Record<number, number> | null | undefined,
): WipBadge | null => {
	const limit = columnWipLimit(column?.status);
	if (limit === null) return null;
	let count: number | undefined;
	if (filtered) {
		const id = column?.status?.id;
		if (id === undefined || !unfilteredCounts) return null;
		count = unfilteredCounts[id] ?? 0;
	} else {
		count = column?.taskCount ?? column?.tasks?.length ?? 0;
	}
	return { count, limit, over: count > limit, unfiltered: filtered };
};

/** Parses the modal's WIP limit field: empty = no limit, otherwise a whole number in range or `undefined` (invalid). */
export const parseWipLimit = (
	value: string | number | null | undefined,
): number | null | undefined => {
	if (value === null || value === undefined) return null;
	const text = String(value).trim();
	if (text === '') return null;
	if (!/^\d+$/.test(text)) return undefined;
	const limit = Number(text);
	return limit >= WIP_LIMIT_MIN && limit <= WIP_LIMIT_MAX ? limit : undefined;
};

export interface StatusFormValues {
	name: string;
	type: string;
	color: string;
	wipLimit: number | null;
	countsInProgress: boolean;
}

export interface StatusSavePlan {
	/** The shared status row (`POST` on create, `PUT /statuses/{id}` on edit), or null when it did not change. */
	shared: { name: string; type: string; color: string } | null;
	/** Only the board settings that changed, for `PATCH .../board`, or null when none did. */
	board: StatusBoardSettings | null;
}

/**
 * Which requests saving the status modal needs. The status row is shared by every workspace that uses it, so it is
 * written only when its own fields changed: a limit-only edit must not overwrite another board's rename. The flag
 * is sent only for an active column, the only type that reads it.
 */
export const statusSavePlan = (
	original: StatusFormValues | null,
	edited: StatusFormValues,
): StatusSavePlan => {
	const sharedFields = {
		name: edited.name,
		type: edited.type,
		color: edited.color,
	};
	const sharedChanged =
		!original ||
		original.name !== edited.name ||
		original.type !== edited.type ||
		original.color !== edited.color;

	const board: StatusBoardSettings = {};
	const originalLimit = original ? original.wipLimit : null;
	if (edited.wipLimit !== originalLimit) board.wip_limit = edited.wipLimit;
	const originalCounts = original ? original.countsInProgress : true;
	if (edited.type === 'active' && edited.countsInProgress !== originalCounts) {
		board.counts_in_progress = edited.countsInProgress;
	}

	return {
		shared: sharedChanged ? sharedFields : null,
		board: Object.keys(board).length ? board : null,
	};
};
