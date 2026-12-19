import { t } from '@/i18n';
import type { TaskLinkRef } from './taskLinks';
import type { TaskWindowTarget } from './taskWindow';

interface WorkspaceRef {
	id: number | string;
	code: string;
}

export interface OpenTaskLinkDeps {
	loadWorkspaces: () => Promise<WorkspaceRef[]>;
	currentWorkspaceId: () => number | string | null | undefined;
	fetchTask: (taskId: number, workspaceId: number) => Promise<unknown>;
	focusTaskWindow: (taskId: number, workspaceCode: string) => Promise<boolean>;
	openTaskWindow?: (target: TaskWindowTarget) => Promise<void>;
	preferTaskWindow?: () => boolean;
	showMain: () => Promise<unknown>;
	navigate: (path: string) => Promise<unknown>;
	openModal: (taskId: number) => void;
}

export type TaskLinkFailure = 'workspace' | 'not_found' | 'forbidden' | 'error';

export type OpenTaskLinkResult =
	{ ok: true } | { ok: false; reason: TaskLinkFailure };

const MESSAGE_KEYS: Record<TaskLinkFailure, string> = {
	workspace: 'general.helpers.openTaskLink.workspace',
	not_found: 'general.helpers.openTaskLink.notFound',
	forbidden: 'general.helpers.openTaskLink.forbidden',
	error: 'general.helpers.openTaskLink.error',
};

export const taskLinkFailureMessage = (reason: TaskLinkFailure): string =>
	t(MESSAGE_KEYS[reason]);

const failureOf = (error: unknown): TaskLinkFailure => {
	const status = (error as { response?: { status?: number } })?.response
		?.status;
	if (status === 404) return 'not_found';
	if (status === 403) return 'forbidden';
	return 'error';
};

export const openTaskLink = async (
	link: TaskLinkRef,
	deps: OpenTaskLinkDeps,
): Promise<OpenTaskLinkResult> => {
	const workspaces = await deps.loadWorkspaces().catch(() => []);
	const currentId = deps.currentWorkspaceId();
	const workspace = link.workspaceCode
		? workspaces.find((w) => w.code === link.workspaceCode)
		: workspaces.find((w) => Number(w.id) === Number(currentId));
	if (!workspace) {
		return { ok: false, reason: link.workspaceCode ? 'workspace' : 'error' };
	}

	const workspaceId = Number(workspace.id);
	if (workspaceId > 0 && Number(currentId) > 0) {
		try {
			await deps.fetchTask(link.taskId, workspaceId);
		} catch (error) {
			return { ok: false, reason: failureOf(error) };
		}
	}

	if (
		await deps.focusTaskWindow(link.taskId, workspace.code).catch(() => false)
	) {
		return { ok: true };
	}
	if (deps.preferTaskWindow?.() && deps.openTaskWindow) {
		const opened = await deps
			.openTaskWindow({
				taskId: link.taskId,
				workspaceCode: workspace.code,
				title: null,
			})
			.then(
				() => true,
				() => false,
			);
		if (opened) {
			return { ok: true };
		}
	}
	await deps.showMain();
	if (workspaceId !== Number(currentId)) {
		await deps.navigate(`/${workspace.code}/list`);
	}
	deps.openModal(link.taskId);
	return { ok: true };
};
