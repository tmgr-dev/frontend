import { Task } from '@/actions/tmgr/tasks';
import $axios from '@/plugins/axios';
import type {
	IcsImportResult,
	RoutineEntry,
	YearStats,
} from '@/types/dailyRoutine';
import { requestCache } from '@/utils/requestCache';
import { ROUTINE_SNAPSHOTS } from '@/utils/routineSnapshotInvalidation';

export const getDailyTasks = async (): Promise<Task[]> => {
	try {
		const {
			data: { data },
		} = await $axios.get(`daily-routines/tasks`);

		return data;
	} catch (error) {
		console.error('Failed to fetch daily tasks:', error);
		throw error;
	}
};

export const getArchivedDailyTasksCount = async (
	signal?: AbortSignal,
): Promise<Number> => {
	try {
		const {
			data: {
				data: { count },
			},
		} = await (signal
			? $axios.get(`daily-routines/tasks/archived/count`, { signal })
			: $axios.get(`daily-routines/tasks/archived/count`));
		return count;
	} catch (error) {
		console.error('Failed to fetch archived daily tasks count:', error);
		throw error;
	}
};

export const getDailyTasksCount = async (): Promise<Number> => {
	try {
		const {
			data: { count },
		} = await $axios.get(`daily-routines/tasks/count`);
		return count;
	} catch (error) {
		console.error('Failed to fetch archived daily tasks count:', error);
		throw error;
	}
};

export const getCompletedDailyTasksCount = async (): Promise<Number> => {
	try {
		const {
			data: { count },
		} = await $axios.get(`daily-routines/tasks/completed/count`);
		return count;
	} catch (error) {
		console.error('Failed to fetch completed daily tasks count:', error);
		throw error;
	}
};

export const createDailyTask = async (task: Task) => {
	try {
		const {
			data: { data },
		} = await $axios.post('daily-routines/tasks', {
			...task,
			is_daily_routine: true,
		});
		requestCache.invalidate(ROUTINE_SNAPSHOTS);

		return data;
	} catch (error) {
		console.error('Failed to create daily task:', error);
		throw error;
	}
};

export interface RoutineScopeOptions {
	scope?: 'single' | 'following' | 'all';
	occurrenceDate?: string;
	baseVersion?: number | null;
	opId?: string;
}

export const updateDailyTask = async (
	taskId: number,
	updates: Partial<Task>,
	options: RoutineScopeOptions = {},
) => {
	try {
		const data = updates as any;
		const payload: any = {
			title: data.title,
			description: data.description || '',
			status: typeof data.status === 'string' ? data.status : 'backlog',
			project_category_id: data.project_category_id || null,
			order: data.order || null,
			user_id: data.user_id,
			checkpoints: data.checkpoints || [],
			approximately_time: data.approximately_time || null,
			settings: data.settings || null,
			is_daily_routine: true,
			is_recurring: data.is_recurring || false,
		};
		if ('routine_label_ids' in data)
			payload.routine_label_ids = data.routine_label_ids;
		if ('scheduled_date' in data) payload.scheduled_date = data.scheduled_date;
		if ('scheduled_time' in data) payload.scheduled_time = data.scheduled_time;

		// Only include recurrence if is_recurring is true
		if (data.is_recurring && data.recurrence) {
			payload.recurrence = data.recurrence;
		}
		if (options.scope) {
			payload.scope = options.scope;
			if (options.occurrenceDate)
				payload.occurrence_date = options.occurrenceDate;
		}
		if (options.opId) payload.op_id = options.opId;
		if (options.baseVersion != null) payload.base_version = options.baseVersion;

		const {
			data: { data: result },
		} = await $axios.put(`daily-routines/tasks/${taskId}`, payload);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);

		return result;
	} catch (error) {
		console.error('Failed to update daily task:', error);
		throw error;
	}
};

export const completeDailyTask = async (taskId: number) => {
	try {
		const {
			data: { data },
		} = await $axios.post(`daily-routines/tasks/${taskId}/complete`);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);

		return data;
	} catch (error) {
		console.error('Failed to complete daily task:', error);
		throw error;
	}
};

export const archiveDailyTask = async (taskId: number) => {
	try {
		const {
			data: { data },
		} = await $axios.post(`daily-routines/tasks/${taskId}/archive`);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);

		return data;
	} catch (error) {
		console.error('Failed to archive daily task:', error);
		throw error;
	}
};

export const getDailyTask = async (taskId: number, date?: string) => {
	const {
		data: { data },
	} = await $axios.get(
		`daily-routines/tasks/${taskId}`,
		date ? { params: { date } } : undefined,
	);

	return data;
};

export const deleteDailyTask = async (
	taskId: number,
	options: Pick<RoutineScopeOptions, 'scope' | 'occurrenceDate'> = {},
) => {
	try {
		const { data } = await $axios.delete(
			`daily-routines/tasks/${taskId}`,
			options.scope
				? {
						params: {
							scope: options.scope,
							occurrence_date: options.occurrenceDate,
						},
					}
				: undefined,
		);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);
		return data;
	} catch (error) {
		console.error('Failed to delete daily task:', error);
		throw error;
	}
};

export const deleteDailyTaskInstance = async (
	taskId: number,
	taskInstanceId: number,
) => {
	try {
		const { data } = await $axios.delete(
			`daily-routines/tasks/${taskId}/instances/${taskInstanceId}`,
		);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);
		return data;
	} catch (error) {
		console.error("Failed to delete daily task's instance:", error);
		throw error;
	}
};

export const completeDailyTaskInstance = async (
	taskId: number,
	taskInstanceId: number,
) => {
	try {
		await $axios.post(
			`daily-routines/tasks/${taskId}/instances/${taskInstanceId}/complete`,
		);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);
	} catch (error) {
		console.error("Failed to complete daily task's instance:", error);
		throw error;
	}
};

// ───── New: calendar virtual expansion ─────

export const expandRoutineRange = async (
	from: string,
	to: string,
	signal?: AbortSignal,
): Promise<RoutineEntry[]> => {
	const {
		data: { data },
	} = await $axios.get('daily-routines/expand', {
		params: { from, to },
		signal,
	});
	return data;
};

export const expandRoutineYearStats = async (
	year: number,
	signal?: AbortSignal,
): Promise<YearStats> => {
	const {
		data: { data },
	} = await $axios.get('daily-routines/expand/stats', {
		params: { year },
		signal,
	});
	return data;
};

export const completeRoutineOn = async (taskId: number, date: string) => {
	const {
		data: { data },
	} = await $axios.post(`daily-routines/tasks/${taskId}/complete-on`, { date });
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return data as {
		instance_id: number;
		task_id: number;
		date: string;
		status: string;
		completed: boolean;
	};
};

export const rescheduleRoutineInstance = async (
	taskId: number,
	instanceId: number | 'virtual',
	scheduledFor: string,
	fromDate?: string,
) => {
	const {
		data: { data },
	} = await $axios.patch(
		`daily-routines/tasks/${taskId}/instances/${instanceId}`,
		fromDate
			? { scheduled_for: scheduledFor, from_date: fromDate }
			: { scheduled_for: scheduledFor },
	);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return data;
};

export const quickCreateRoutine = async (payload: {
	title: string;
	date?: string;
	time?: string;
	routine_label_ids?: number[];
}) => {
	const { date, time, ...rest } = payload;
	const {
		data: { data },
	} = await $axios.post('daily-routines/tasks/quick', {
		...rest,
		scheduled_date: date,
		scheduled_time: time,
	});
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return data;
};

export const importRoutinesIcs = async (
	file: File,
	mode: 'skip' | 'replace' = 'skip',
): Promise<IcsImportResult> => {
	const fd = new FormData();
	fd.append('file', file);
	fd.append('mode', mode);
	const { data } = await $axios.post('daily-routines/ics/import', fd);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return data as IcsImportResult;
};

export const exportRoutinesIcsUrl = (ids?: number[]): string => {
	const base = (($axios.defaults.baseURL as string) || '').replace(/\/$/, '');
	const qs = ids && ids.length ? `?ids=${ids.join(',')}` : '';
	return `${base}/daily-routines/ics/export${qs}`;
};

export const downloadRoutinesIcs = async (ids?: number[]): Promise<Blob> => {
	const { data } = await $axios.get('daily-routines/ics/export', {
		params: ids && ids.length ? { ids: ids.join(',') } : {},
		responseType: 'blob',
	});
	return data as Blob;
};

export const convertRoutineToTask = async (
	taskId: number,
	payload: { workspace_id: number; project_category_id?: number | null },
): Promise<Task> => {
	const {
		data: { data },
	} = await $axios.post(`daily-routines/tasks/${taskId}/convert`, payload);

	// The task now lives in a regular workspace list — drop stale caches.
	requestCache.invalidate(/^task/);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);

	return data;
};
