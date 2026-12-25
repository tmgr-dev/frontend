import { activeScreen } from '@/components/desktop/rail/activeScreen';
import type { DockedScreen } from '@/components/desktop/rail/railState';
import {
	focusTaskWindow,
	openTaskWindow,
	taskWindowTarget,
} from './taskWindow';

interface WorkspaceRef {
	id: number | string;
	code: string;
}

interface WorkspaceStore {
	state: {
		workspaces?: WorkspaceRef[];
		sessionGeneration?: number;
		user?: { id?: number | string | null } | null;
	};
	getters: { currentWorkspaceId: number | string | null | undefined };
	commit: (type: string, payload: unknown) => void;
	dispatch?: (type: string, payload?: unknown) => Promise<unknown>;
}

interface Navigator {
	push: (location: string) => unknown;
}

interface TaskRef {
	taskId: number | string;
	workspaceId?: number | string | null;
}

export const openTaskInWorkspace = async (
	{ taskId, workspaceId }: TaskRef,
	store: WorkspaceStore,
	router: Navigator,
): Promise<void> => {
	if (
		workspaceId == null ||
		Number(workspaceId) === Number(store.getters.currentWorkspaceId)
	) {
		store.commit('setCurrentTaskIdForModal', taskId);
		return;
	}

	const workspace = store.state.workspaces?.find(
		(w) => Number(w.id) === Number(workspaceId),
	);
	if (!workspace) return;

	await router.push(`/${workspace.code}/list`);
	store.commit('setCurrentTaskIdForModal', taskId);
};

export const openTaskPreferringWindow = async (
	ref: TaskRef,
	store: WorkspaceStore,
	router: Navigator,
	showMain?: () => unknown,
	focusWindow: (
		taskId: number,
		workspaceCode: string,
	) => Promise<boolean> = focusTaskWindow,
	openWindow: (
		target: NonNullable<ReturnType<typeof taskWindowTarget>>,
	) => Promise<void> = openTaskWindow,
): Promise<void> => {
	const workspaceId = ref.workspaceId ?? store.getters.currentWorkspaceId;
	const code = store.state.workspaces?.find(
		(w) => Number(w.id) === Number(workspaceId),
	)?.code;
	if (
		code &&
		(await focusWindow(Number(ref.taskId), code).catch(() => false))
	) {
		return;
	}
	const target = taskWindowTarget(
		{ id: ref.taskId, workspace_id: workspaceId },
		store.state.workspaces,
		null,
	);
	if (
		target &&
		(await openWindow(target).then(
			() => true,
			() => false,
		))
	) {
		return;
	}
	await showMain?.();
	await openTaskInWorkspace(ref, store, router);
};

interface RouteRef {
	name?: unknown;
	params?: Record<string, unknown>;
}

interface TimerTask {
	id: number | string;
	title?: string | null;
	workspace_id?: number | string | null;
	workspace_code?: string | null;
	workspace?: { id?: number | string | null; code?: string | null } | null;
}

const inlineWorkspaceCode = (task: TimerTask): string | null => {
	const code = task.workspace?.code ?? task.workspace_code;
	return typeof code === 'string' && code.trim() ? code.trim() : null;
};

const findWorkspaceById = (
	list: WorkspaceRef[] | undefined,
	workspaceId: number | string | null | undefined,
): WorkspaceRef | undefined =>
	workspaceId == null
		? undefined
		: list?.find((w) => Number(w.id) === Number(workspaceId));

export const TASK_MODAL_ROUTES: readonly string[] = [
	'WorkspaceTasksList',
	'CurrentTasksList',
	'FallbackTasksList',
	'ArchiveTasksList',
	'ArchiveTasksListWithWorkspace',
	'WorkspaceBoard',
	'Board',
	'FallbackBoard',
];

export const isOnTaskListOrBoard = (
	route: RouteRef | null | undefined,
	dockedScreen: DockedScreen | string | null | undefined = activeScreen.value,
): boolean =>
	!dockedScreen &&
	typeof route?.name === 'string' &&
	TASK_MODAL_ROUTES.includes(route.name);

export const openTimerTask = async (
	task: TimerTask,
	store: WorkspaceStore,
	router: Navigator,
	route: RouteRef | null | undefined,
	dockedScreen: DockedScreen | string | null = activeScreen.value,
	openWindow: (
		target: NonNullable<ReturnType<typeof taskWindowTarget>>,
	) => Promise<void> = openTaskWindow,
	focusWindow: (
		taskId: number,
		workspaceCode: string,
	) => Promise<boolean> = focusTaskWindow,
): Promise<void> => {
	const taskWorkspaceId = task.workspace_id ?? task.workspace?.id;
	let workspaceId = taskWorkspaceId ?? store.getters.currentWorkspaceId;
	let workspaces = store.state.workspaces;
	let workspace = findWorkspaceById(workspaces, workspaceId);
	const inlineCode = inlineWorkspaceCode(task);
	if (!workspace && !inlineCode && typeof store.dispatch === 'function') {
		const sessionGeneration = store.state.sessionGeneration;
		const userId = store.state.user?.id;
		await store.dispatch('loadWorkspaces').catch(() => []);
		if (
			store.state.sessionGeneration !== sessionGeneration ||
			store.state.user?.id !== userId
		) {
			return;
		}
		workspaceId = taskWorkspaceId ?? store.getters.currentWorkspaceId;
		workspaces = store.state.workspaces;
		workspace = findWorkspaceById(workspaces, workspaceId);
	}
	const resolvedWorkspace =
		workspace ??
		(inlineCode && workspaceId != null
			? { id: workspaceId, code: inlineCode }
			: undefined);
	const effectiveDocked = dockedScreen ?? activeScreen.value;
	const routeWorkspaceCode = route?.params?.workspace_code;
	const workspaceMatchesRoute =
		!routeWorkspaceCode || routeWorkspaceCode === resolvedWorkspace?.code;
	const inPlace =
		Boolean(resolvedWorkspace) &&
		isOnTaskListOrBoard(route, effectiveDocked) &&
		workspaceMatchesRoute &&
		Number(resolvedWorkspace!.id) === Number(store.getters.currentWorkspaceId);
	if (inPlace) {
		await openTaskInWorkspace({ taskId: task.id, workspaceId }, store, router);
		return;
	}
	const target = taskWindowTarget(task, workspaces, resolvedWorkspace ?? null);
	if (target) {
		if (
			await focusWindow(target.taskId, target.workspaceCode).catch(() => false)
		) {
			return;
		}
		try {
			await openWindow(target);
			return;
		} catch {
			/* no native window available: fall back to the in-app task modal */
		}
	}
	if (dockedScreen || activeScreen.value) return;
	await openTaskInWorkspace({ taskId: task.id, workspaceId }, store, router);
};
