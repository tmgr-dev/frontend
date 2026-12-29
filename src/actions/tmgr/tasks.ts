import { FormSetting } from '@/actions/tmgr/settings';
import { User } from '@/actions/tmgr/user';
import $axios from '@/plugins/axios';
import store from '@/store';
import type { TaskPriority } from '@/types/dashboard';
import objectToQueryString from '@/utils/objectToQueryString';
import type { PersonaAssignee } from '@/utils/personas';
import { requestCache } from '@/utils/requestCache';
import { AxiosRequestConfig } from 'axios';

export interface Task {
	id: number | undefined;
	approximately_time: number;
	assignees: Record<string, any>[] | number[];
	persona_assignees?: PersonaAssignee[] | string[];
	category:
		| number
		| {
				id: number;
				title: string;
				code: string;
		  };
	title: string;
	status: string;
	description: string | null;
	description_json: Record<string, any> | null;
	common_time: number;
	is_daily_routine: boolean;
	order: number;
	project_category_id?: number | null;
	category_tasks_sequence_id?: number | null;
	priority?: TaskPriority | null;
	/** TM-1142: the task is blocked; it stays in its column. */
	blocked?: boolean;
	blocked_at?: string | null;
	blocked_reason?: string | null;
	/** Id of the person who blocked it; null when a persona or plugin did. */
	blocked_by?: number | null;
	settings?: FormSetting[];
	start_time: number;
	status_id: number;
	user: Pick<User, 'id' | 'name'>;
	user_id: number;
	workspace_id?: number;
	checkpoints?: Array<{
		description: string;
		start: number;
		end: number;
		checked: boolean;
		inputType: string;
	}>;
	is_recurring?: boolean;
	scheduled_date?: string | null;
	scheduled_time?: { hours: number; minutes: number } | null;
	recurrence?: Record<string, any> | null;
	relationTypeWithTask?: any[];
	mentioned_people?: { page_id: number; slug: string; title: string }[];
	created_at?: string;
	updated_at?: string;
	deleted_at?: string | null;
}

interface LinkResponse {
	success: 1 | 0;
	link?: string;
	meta?: {
		title: string;
		description: string;
		image: {
			url: string;
		};
	};
}

export interface PaginationMeta {
	current_page: number;
	per_page: number;
	total: number;
	last_page: number;
	from: number;
	to: number;
	total_seconds?: number | string;
}

export interface PaginatedResponse<T> {
	data: T[];
	meta: PaginationMeta;
}

interface GetTasksParams extends AxiosRequestConfig {
	page?: number;
	per_page?: number;
	params?: {
		search?: string | null;
		project_category_id?: number | null;
		[key: string]: any;
	};
}

export const getTasks = async (
	params: GetTasksParams,
	current = true,
): Promise<PaginatedResponse<Task>> => {
	const { data } = await $axios.get(`tasks/${current ? 'current' : ''}`, {
		params: {
			page: params.page,
			per_page: params.per_page,
			...params.params,
		},
		signal: params.signal,
	});

	return data;
};

export const getTasksIndexes = async (
	categoryId: null | number = null,
	workspaceId?: number,
) => {
	const query = [
		categoryId ? `category=${categoryId}` : '',
		workspaceId ? `workspace_id=${workspaceId}` : '',
	].filter(Boolean);
	const {
		data: {
			data: { index },
		},
	} = await $axios.get(
		`tasks/indexes${query.length ? `?${query.join('&')}` : ''}`,
	);

	return index;
};

export const getTask = async (
	taskId: number,
	useCache: boolean = false,
): Promise<Task> => {
	const cacheKey = `task-${taskId}`;

	return requestCache.getOrFetch<Task>(
		cacheKey,
		async () => {
			const {
				data: { data },
			} = await $axios.get(`tasks/${taskId}`);
			data.common_time = data.common_time || 0;
			return data;
		},
		{ ttl: 60000, cache: useCache },
	);
};

export const refreshAssignedTask = async (taskId: number) => {
	const task = await getTask(taskId, false);
	store.commit('updateSingleTask', task);
	return task;
};

export const createTask = async (task: Task) => {
	const {
		data: { data },
	} = await $axios.post('tasks', task);

	requestCache.invalidate(/^tasks-status-/);
	requestCache.invalidate(/^task-/);

	return data;
};

export const optimizeWithAI = async (text: string) => {
	const {
		data: { data },
	} = await $axios.post('ai/optimize', { text });

	return data;
};

export const updateTask = async (
	taskId: number,
	task: Task,
	sourceInstanceId?: string,
) => {
	const config = sourceInstanceId
		? { headers: { 'X-Source-Instance-Id': sourceInstanceId } }
		: {};
	const {
		data: { data },
	} = await $axios.put(`tasks/${taskId}`, task, config);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

export const updateStatusOfTasks = async (
	taskIds: Array<number>,
	statusId: number,
) => {
	await $axios.put(`statuses/${statusId}/tasks`, { task_ids: taskIds });

	taskIds.forEach((id) => requestCache.invalidate(`task-${id}`));
	requestCache.invalidate(/^tasks-status-/);
};

export const updateTaskPartially = async (taskId: number, task: Task) => {
	const {
		data: { data },
	} = await $axios.patch(`tasks/${taskId}`, task);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

export const deleteTask = async (taskId: number) => {
	const {
		data: { data },
	} = await $axios.delete(`/tasks/${taskId}`);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);
	store.commit('incrementReloadActiveTasksKey');

	return data.deleted_at;
};

export const restoreDeletedTask = async (taskId: number) => {
	const {
		data: { data },
	} = await $axios.post(`/tasks/${taskId}/restore`);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data.deleted_at;
};

export const getTasksByStatus = async (
	statusId: number | string,
	params: GetTasksParams,
): Promise<PaginatedResponse<Task>> => {
	const { data } = await $axios.get(`tasks/status/${statusId}`, {
		params: {
			page: params.page,
			per_page: params.per_page,
			...params.params,
		},
		signal: params.signal,
	});

	return data;
};

export const getSortedTasksByStatus = async (
	statusId: number,
	params: AxiosRequestConfig,
	useCache: boolean = false,
) => {
	const { signal: _signal, ...cacheParams } = params ?? {};
	const cacheKey = requestCache.generateKey(
		`tasks-status-${statusId}`,
		cacheParams,
	);

	if (useCache) {
		const cached = requestCache.get<Task[]>(cacheKey);
		if (cached) {
			return cached;
		}
	}

	return requestCache.getOrFetch(
		cacheKey,
		async () => {
			const {
				data: { data },
			} = await $axios.get(`tasks/status/${statusId}?all`, params);

			return data.sort((a: { order: number }, b: { order: number }) => {
				if (a.order < b.order) {
					return -1;
				}
				if (a.order > b.order) {
					return 1;
				}
				return 0;
			});
		},
		{ ttl: 30000, cache: useCache },
	);
};

export const getTasksByStatusPage = async (
	statusId: number,
	params: Record<string, unknown>,
	signal?: AbortSignal,
): Promise<{ data: Task[]; meta?: Record<string, any> }> => {
	const { data } = await $axios.get(`tasks/status/${statusId}`, {
		params,
		signal,
	});
	return data;
};

export type TaskMoveBody = {
	status_id: number;
	after_id?: number;
	before_id?: number;
	position?: 'top' | 'bottom';
};

export const moveTask = async (
	taskId: number,
	body: TaskMoveBody,
	sourceInstanceId?: string,
): Promise<{ data: Task; meta?: { renumbered?: boolean } }> => {
	const config = sourceInstanceId
		? { headers: { 'X-Source-Instance-Id': sourceInstanceId } }
		: {};
	const { data } = await $axios.post(`tasks/${taskId}/move`, body, config);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

export const getBatchTasksByStatuses = async (
	statusIds: number[],
	params: AxiosRequestConfig = {},
): Promise<Record<number, Task[]>> => {
	const results = await Promise.all(
		statusIds.map((statusId) =>
			getSortedTasksByStatus(statusId, params, true)
				.then((tasks) => ({ statusId, tasks }))
				.catch(() => ({ statusId, tasks: [] })),
		),
	);

	return results.reduce(
		(acc, { statusId, tasks }) => {
			acc[statusId] = tasks;
			return acc;
		},
		{} as Record<number, Task[]>,
	);
};

export const updateTaskStatus = async (
	taskId: number,
	status: string | number,
) => {
	const {
		data: { data },
	} = await $axios.put(`tasks/${taskId}/${status}`);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

export const getLaunchedTasks = async () => {
	const {
		data: { data },
	} = await $axios.get('tasks/runned');

	return data;
};

export const addTaskAssignee = async (taskId: number, userId: number) => {
	const {
		data: { data },
	} = await $axios.post(`tasks/${taskId}/assign/${userId}`);

	return data.assignees;
};

export const deleteTaskAssignee = async (taskId: number, userId: number) => {
	const {
		data: { data },
	} = await $axios.delete(`tasks/${taskId}/assign/${userId}`);

	requestCache.invalidate(`task-${taskId}`);

	return data.assignees;
};

export const assignPersonaToTask = async (taskId: number, uuid: string) => {
	const {
		data: { data },
	} = await $axios.post(`tasks/${taskId}/personas/${uuid}`);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

export const unassignPersonaFromTask = async (taskId: number, uuid: string) => {
	const {
		data: { data },
	} = await $axios.delete(`tasks/${taskId}/personas/${uuid}`);

	requestCache.invalidate(`task-${taskId}`);
	requestCache.invalidate(/^tasks-status-/);

	return data;
};

/** `workspaceId` pins the call to that workspace (the desktop tray lists cloud and local timers together). */
const timerTarget = (workspaceId?: number | null) =>
	workspaceId === undefined || workspaceId === null
		? undefined
		: { params: { workspace_id: workspaceId } };

export const startTaskTimeCounter = async (
	taskId: number,
	workspaceId?: number | null,
) => {
	const {
		data: { data },
	} = await $axios.post(
		`tasks/${taskId}/countdown`,
		undefined,
		timerTarget(workspaceId),
	);

	requestCache.invalidate(`task-${taskId}`);
	store.commit('incrementReloadActiveTasksKey');

	return data;
};

export const stopTaskTimeCounter = async (
	taskId: number,
	workspaceId?: number | null,
) => {
	const {
		data: { data },
	} = await $axios.delete(
		`tasks/${taskId}/countdown`,
		timerTarget(workspaceId),
	);

	requestCache.invalidate(`task-${taskId}`);
	store.commit('incrementReloadActiveTasksKey');

	return data;
};

export const updateTaskTimeCounter = async (
	taskId: number,
	payload: { common_time: number },
) => {
	const {
		data: { data },
	} = await $axios.put(`tasks/${taskId}/time`, payload);

	requestCache.invalidate(`task-${taskId}`);

	return data;
};

type taskOrder = {
	id: number;
	order: number;
};

export const updateTaskOrders = async (payload: { tasks: taskOrder[] }) => {
	await $axios.put('/tasks/update-orders', payload);

	requestCache.invalidate(/^tasks-status-/);
};

type exportType = 'csv' | 'jpg' | 'xlsx';

interface ExportSettings {
	round_hours_up?: boolean;
	zero_expected_weekends?: boolean;
	weekend_days?: number[];
	custom_holidays?: string[];
	parse_date_from_title?: boolean;
	include_explanations?: boolean;
}

export const exportTasks = async (
	exportType: exportType,
	params: { ids: number[]; per_hour?: number } & ExportSettings,
) => {
	const { data } = await $axios.get(
		`exports/tasks/${exportType}?${objectToQueryString(params)}`,
		{
			responseType: 'blob',
			timeout: 600000,
		},
	);

	return data;
};

export const fetchLinkMetadata = async (url: string): Promise<LinkResponse> => {
	try {
		const { data } = await $axios.post(`/fetch-link-metadata`, { url });

		return {
			success: 1,
			link: url,
			meta: {
				title: data.title || '',
				description: data.description || '',
				image: {
					url: data.image || '',
				},
			},
		};
	} catch (error) {
		console.error('Error fetching link metadata:', error);
		return {
			success: 0,
		};
	}
};
