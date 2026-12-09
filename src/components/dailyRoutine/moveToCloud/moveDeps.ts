import { t } from '@/i18n';
import {
	CloudError,
	type MoveDeps,
	type MoveMode,
	type MoveTarget,
} from './batch';
import { firstActiveStatusId, type CloudApi } from './cloud';
import {
	buildRoutineRequest,
	buildTaskRequest,
	type LocalLabel,
} from './payload';

const labelResolver = (api: CloudApi) => {
	let known: Promise<Map<string, number>> | null = null;
	return async (
		workspaceId: number,
		labels: LocalLabel[] = [],
	): Promise<number[]> => {
		if (!labels.length) return [];
		known ??= api
			.labels(workspaceId)
			.then((list) => new Map(list.map((l) => [l.name.toLowerCase(), l.id])))
			.catch((error) => {
				known = null;
				throw error;
			});
		const byName = await known;
		const ids: number[] = [];
		for (const label of labels) {
			const key = label.name.toLowerCase();
			let id = byName.get(key);
			if (id == null) {
				id = (await api.createLabel(workspaceId, label)).id;
				byName.set(key, id);
			}
			if (!ids.includes(id)) ids.push(id);
		}
		return ids;
	};
};

export const createMoveDeps = (
	api: CloudApi,
	removeLocal: (id: number) => Promise<void>,
): MoveDeps => {
	const resolveLabels = labelResolver(api);
	return {
		create: async (routine, mode, target, key) => {
			if (mode === 'routines') {
				const labelIds = await resolveLabels(
					target.workspaceId,
					routine.labels,
				);
				const { path, body } = buildRoutineRequest(
					routine,
					target.workspaceId,
					labelIds,
				);
				return api.createRoutine(path, body);
			}
			return api.createTask(
				buildTaskRequest(routine, {
					workspaceId: target.workspaceId,
					categoryId: target.categoryId,
					statusId: target.statusId as number,
				}),
				key,
			);
		},
		removeLocal,
		addComment: (target, cloudId, message, key) =>
			api.addComment(target.workspaceId, cloudId, message, key),
	};
};

export const prepareTarget = async (
	api: CloudApi,
	mode: MoveMode,
	workspaceId: number,
	categoryId: number | null,
): Promise<MoveTarget> => {
	if (mode === 'routines')
		return { workspaceId, categoryId: null, statusId: null };
	const statusId = firstActiveStatusId(await api.statuses(workspaceId));
	if (statusId === null)
		throw new CloudError(
			'rejected',
			t('dailyRoutine.moveToCloud.messages.noActiveStatus'),
		);
	return { workspaceId, categoryId, statusId };
};
