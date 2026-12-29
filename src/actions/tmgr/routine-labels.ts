import $axios from '@/plugins/axios';
import type { RoutineLabel } from '@/types/dailyRoutine';
import { requestCache } from '@/utils/requestCache';
import { ROUTINE_SNAPSHOTS } from '@/utils/routineSnapshotInvalidation';

export type RoutineLabelRecord = RoutineLabel & { position?: number };

const unwrap = <T>(body: any): T => (body?.data ?? body) as T;

export const getRoutineLabels = async (
	signal?: AbortSignal,
): Promise<RoutineLabelRecord[]> => {
	const { data } = await $axios.get('daily-routines/labels', { signal });
	return unwrap<RoutineLabelRecord[]>(data) ?? [];
};

export const createRoutineLabel = async (payload: {
	name: string;
	color: string;
}): Promise<RoutineLabelRecord> => {
	const { data } = await $axios.post('daily-routines/labels', payload);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return unwrap<RoutineLabelRecord>(data);
};

export const updateRoutineLabel = async (
	id: number,
	patch: { name?: string; color?: string; position?: number },
): Promise<RoutineLabelRecord> => {
	const { data } = await $axios.patch(`daily-routines/labels/${id}`, patch);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
	return unwrap<RoutineLabelRecord>(data);
};

export const deleteRoutineLabel = async (id: number): Promise<void> => {
	await $axios.delete(`daily-routines/labels/${id}`);
	requestCache.invalidate(ROUTINE_SNAPSHOTS);
};
