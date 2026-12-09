import { t } from '@/i18n';
import { CloudError } from './batch';

export { CloudError };

export interface Http {
	get(url: string, config?: any): Promise<{ data: any }>;
	post(url: string, body?: unknown, config?: any): Promise<{ data: any }>;
}

export interface CloudStatus {
	id: number;
	name?: string;
	pivot?: { is_active?: number | boolean; order?: number };
}

export interface CloudCategory {
	id: number;
	title: string;
}

export interface CloudLabel {
	id: number;
	name: string;
}

export interface CloudApi {
	labels(workspaceId: number): Promise<CloudLabel[]>;
	createLabel(
		workspaceId: number,
		label: { name: string; color: string },
	): Promise<CloudLabel>;
	statuses(workspaceId: number): Promise<CloudStatus[]>;
	categories(workspaceId: number): Promise<CloudCategory[]>;
	createRoutine(
		path: string,
		body: Record<string, any>,
	): Promise<{ id: number | null }>;
	createTask(
		body: Record<string, any>,
		key: string,
	): Promise<{ id: number | null }>;
	addComment(
		workspaceId: number,
		taskId: number,
		message: string,
		key: string,
	): Promise<void>;
}

export const toCloudError = (error: unknown): CloudError => {
	if (error instanceof CloudError) return error;
	const response = (error as any)?.response;
	if (!response)
		return new CloudError(
			'network',
			(error as Error)?.message ||
				t('dailyRoutine.moveToCloud.messages.serverUnreachable'),
		);
	if (response.status === 401)
		return new CloudError(
			'auth',
			response.data?.message ||
				t('dailyRoutine.moveToCloud.messages.sessionExpired'),
		);
	return new CloudError(
		'rejected',
		response.data?.message ||
			response.data?.error ||
			`The server answered ${response.status}.`,
	);
};

export const firstActiveStatusId = (statuses: CloudStatus[]): number | null => {
	const active = statuses
		.filter((s) => s.pivot?.is_active)
		.sort(
			(a, b) => (a.pivot?.order ?? 0) - (b.pivot?.order ?? 0) || a.id - b.id,
		);
	return active[0]?.id ?? null;
};

export const createCloudApi = (
	http: Http,
	options: { refreshSession?: () => Promise<void> } = {},
): CloudApi => {
	const send = async <T>(call: () => Promise<T>): Promise<T> => {
		try {
			return await call();
		} catch (first) {
			const failure = toCloudError(first);
			if (failure.kind !== 'auth' || !options.refreshSession) throw failure;
			try {
				await options.refreshSession();
				return await call();
			} catch (second) {
				throw toCloudError(second);
			}
		}
	};
	const headers = (
		workspaceId: number,
		extra: Record<string, string> = {},
	) => ({
		headers: { 'X-Workspace-Id': String(workspaceId), ...extra },
	});
	const created = (response: { data: any }) => {
		const id = response.data?.data?.id ?? response.data?.id;
		if (id == null)
			throw new CloudError(
				'rejected',
				t('dailyRoutine.moveToCloud.messages.notConfirmed'),
			);
		return { id };
	};
	return {
		labels: (workspaceId) =>
			send(
				async () =>
					(await http.get('daily-routines/labels', headers(workspaceId))).data
						?.data ?? [],
			),
		createLabel: (workspaceId, label) =>
			send(async () => {
				const response = await http.post(
					'daily-routines/labels',
					label,
					headers(workspaceId),
				);
				return response.data?.data ?? response.data;
			}),
		statuses: (workspaceId) =>
			send(
				async () =>
					(
						await http.get(
							`workspaces/${workspaceId}/statuses`,
							headers(workspaceId),
						)
					).data?.data ?? [],
			),
		categories: (workspaceId) =>
			send(
				async () =>
					(
						await http.get(
							`project_categories?all&workspace_id=${workspaceId}`,
							headers(workspaceId),
						)
					).data?.data ?? [],
			),
		createRoutine: (path, body) =>
			send(async () =>
				created(await http.post(path, body, headers(body.workspace_id))),
			),
		createTask: (body, key) =>
			send(async () =>
				created(
					await http.post(
						'tasks',
						body,
						headers(body.workspace_id, { 'Idempotency-Key': key }),
					),
				),
			),
		addComment: (workspaceId, taskId, message, key) =>
			send(async () => {
				await http.post(
					`tasks/${taskId}/comments`,
					{ message },
					headers(workspaceId, { 'Idempotency-Key': key }),
				);
			}),
	};
};
