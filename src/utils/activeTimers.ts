export interface TimerTask {
	id: number | string;
	title?: string | null;
	start_time?: number | null;
	common_time?: number | null;
	workspace_id?: number | string | null;
}

export const formatElapsed = (seconds: number): string => {
	const h = Math.floor(seconds / 3600);
	const m = Math.floor((seconds % 3600) / 60);
	const s = seconds % 60;
	return [h, m, s].map((n) => String(n).padStart(2, '0')).join(':');
};

export const taskElapsed = (task: TimerTask, now: number): number => {
	const started =
		(task.start_time ?? 0) > 0 ? now - (task.start_time as number) : 0;
	return Math.max(0, (task.common_time || 0) + started);
};

export const totalElapsed = (tasks: TimerTask[], now: number): number =>
	tasks.reduce((sum, task) => sum + taskElapsed(task, now), 0);
