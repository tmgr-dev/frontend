import $axios from '@/plugins/axios';
import { requestCache } from '@/utils/requestCache';

export interface StatusPivot {
	workspace_id: number;
	status_id: number;
	is_active: number;
	order: number;
	/** TM-1135: this board's WIP limit for the column; null or missing = no limit. */
	wip_limit?: number | null;
	/** TM-1135: whether an active column counts as in progress; missing = counts. */
	counts_in_progress?: boolean;
}

export interface StatusBoardSettings {
	wip_limit?: number | null;
	counts_in_progress?: boolean;
}

export interface Status {
	id: number;
	name: string;
	color: string;
	type: string;
	user_id: number;
	created_at: string;
	updated_at: string;
	pivot: StatusPivot;
}

export const getStatusesOfWorkspace = async (
	workspaceId: number,
): Promise<Status[]> =>
	requestCache.getOrFetch<Status[]>(
		`statuses-workspace-${workspaceId}`,
		async () => {
			const {
				data: { data },
			} = await $axios.get(`/workspaces/${workspaceId}/statuses`);
			return data;
		},
		{ ttl: 300000 },
	);

/**
 * A workspace's columns with their board pivot (order and TM-1135 settings), the list the board itself reads.
 * Prefer it over {@link getStatusesOfWorkspace} where the pivot matters, e.g. the backlog timer prompt.
 */
export const getBoardStatusesOfWorkspace = async (
	workspaceId: number,
): Promise<Status[]> =>
	requestCache.getOrFetch<Status[]>(
		`statuses-workspace-board-${workspaceId}`,
		async () => {
			const response = (await $axios.get('/workspaces/statuses', {
				params: { workspace_id: workspaceId },
			})) as { data: { data: Status[] } };
			return response.data.data;
		},
		{ ttl: 300000 },
	);

/** TM-1135: changes only the given board settings of one column in one workspace. */
export const updateStatusBoardSettings = async (
	workspaceId: number,
	statusId: number,
	settings: StatusBoardSettings,
): Promise<StatusPivot> => {
	const response = (await $axios.patch(
		`/workspaces/${workspaceId}/statuses/${statusId}/board`,
		settings,
	)) as { data: { data: StatusPivot } };
	const data = response.data.data;

	requestCache.invalidate('statuses');
	requestCache.invalidate(/^statuses-workspace-/);
	requestCache.invalidate('workspace-statuses');

	return data;
};

/** TM-1135: unfiltered task counts per column, keyed by status id. */
export const getStatusTaskCounts = async (
	workspaceId: number,
): Promise<Record<number, number>> => {
	const response = (await $axios.get(
		`/workspaces/${workspaceId}/statuses/task-counts`,
	)) as { data: { data: { status_id: number; count: number }[] } };
	const counts: Record<number, number> = {};
	for (const row of response.data.data || []) {
		counts[Number(row.status_id)] = Number(row.count) || 0;
	}
	return counts;
};

export const getStatuses = async (
	useCache: boolean = true,
): Promise<Status[]> => {
	const cacheKey = 'statuses';

	return requestCache.getOrFetch<Status[]>(
		cacheKey,
		async () => {
			const {
				data: { data },
			} = await $axios.get('/workspaces/statuses');
			return data;
		},
		{ ttl: 300000, cache: useCache },
	);
};

export const createStatus = async (workspaceId: number, payload: Status) => {
	const {
		data: { data },
	} = await $axios.post(`/workspaces/${workspaceId}/statuses`, payload);

	requestCache.invalidate('statuses');

	requestCache.invalidate(/^statuses-workspace-/);
	requestCache.invalidate('workspace-statuses');

	return data;
};

export const updateStatus = async (statusId: number, payload: Status) => {
	const {
		data: { data },
	} = await $axios.put(`/statuses/${statusId}`, payload);

	requestCache.invalidate('statuses');

	requestCache.invalidate(/^statuses-workspace-/);
	requestCache.invalidate('workspace-statuses');

	return data;
};

export const deleteStatus = async (statusId: number) => {
	await $axios.delete(`/statuses/${statusId}`);

	requestCache.invalidate('statuses');

	requestCache.invalidate(/^statuses-workspace-/);
	requestCache.invalidate('workspace-statuses');
};
