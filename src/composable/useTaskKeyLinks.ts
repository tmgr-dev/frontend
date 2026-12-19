import {
	getCategories,
	getCategoriesOfWorkspace,
} from '@/actions/tmgr/categories';
import { getTasks } from '@/actions/tmgr/tasks';
import { activeScreen } from '@/components/desktop/rail/activeScreen';
import router from '@/router';
import store from '@/store';
import { isDesktopApp } from '@/utils/desktop';
import { isOnTaskListOrBoard } from '@/utils/openTaskInWorkspace';
import { taskIdForModal } from '@/utils/pages/taskLinks';
import type { ParsedTmgrUrl } from '@/utils/pages/tmgrLinks';
import { pickTaskByKey, taskKeyPrefixes } from '@/utils/taskKeys';
import {
	focusTaskWindow,
	isInDetachedWindow,
	isInTaskWindow,
	openTaskWindow,
	taskWindowTarget,
} from '@/utils/taskWindow';
import { ref } from 'vue';

const prefixes = ref<string[]>([]);
let loadedFor: number | null = null;

/**
 * The key prefixes of the current workspace, loaded once and shared by every
 * rendered message. Categories come from the request cache, so a whole comment
 * list costs at most one extra request. Prefixes differ per workspace, so the
 * load is keyed by the workspace the user is looking at rather than reset from
 * the store — the store must not import this module (it would close the
 * store -> actions -> axios -> store cycle).
 */
export const useTaskKeyPrefixes = () => {
	const workspaceId = store.getters.currentWorkspaceId ?? null;
	if (workspaceId !== loadedFor) {
		loadedFor = workspaceId;
		prefixes.value = [];
		getCategories()
			.then((categories) => {
				if (loadedFor === workspaceId) {
					prefixes.value = taskKeyPrefixes(categories as never[]);
				}
			})
			.catch(() => {
				if (loadedFor === workspaceId) {
					prefixes.value = [];
				}
			});
	}
	return prefixes;
};

export const workspaceKeyPrefixes = async (
	workspaceId: number,
): Promise<string[]> =>
	taskKeyPrefixes((await getCategoriesOfWorkspace(workspaceId)) as never[]);

export const resolveTaskByKey = async (key: string) => {
	try {
		const response = await getTasks({
			page: 1,
			per_page: 20,
			params: { search: key },
		});
		return pickTaskByKey(response?.data || [], key) ?? null;
	} catch {
		return null;
	}
};

const shouldOpenTaskInWindow = (): boolean =>
	isInTaskWindow() ||
	(isDesktopApp() &&
		!isOnTaskListOrBoard(router.currentRoute?.value, activeScreen.value));

/**
 * Open the task a key names. The key is not an id, so it is resolved through
 * the same search the user would type; a key nobody owns simply does nothing.
 */
export const openTaskByKey = async (key: string): Promise<boolean> => {
	try {
		const task = await resolveTaskByKey(key);
		if (!task) {
			return false;
		}
		if (shouldOpenTaskInWindow()) {
			const target = taskWindowTarget(
				task,
				store.state.workspaces,
				store.getters.currentWorkspace,
			);
			if (!target) return false;
			const focused = await focusTaskWindow(
				target.taskId,
				target.workspaceCode,
			).catch(() => false);
			if (focused) return true;
			try {
				await openTaskWindow(target);
				return true;
			} catch {
				if (!isInTaskWindow() && !activeScreen.value) {
					store.commit('setCurrentTaskIdForModal', task.id);
					return true;
				}
				return false;
			}
		}
		store.commit('setCurrentTaskIdForModal', task.id);
		return true;
	} catch {
		return false;
	}
};

export const openTaskLinkInModal = (parsed: ParsedTmgrUrl): boolean => {
	const taskId = taskIdForModal(parsed, isInDetachedWindow());
	if (!taskId) return false;
	if (shouldOpenTaskInWindow()) {
		const target = taskWindowTarget(
			{ id: taskId },
			store.state.workspaces,
			store.getters.currentWorkspace,
		);
		if (!target) return false;
		void focusTaskWindow(target.taskId, target.workspaceCode)
			.catch(() => false)
			.then((focused) =>
				focused
					? undefined
					: openTaskWindow(target).catch(() => {
							if (!isInTaskWindow() && !activeScreen.value) {
								store.commit('setCurrentTaskIdForModal', taskId);
							}
						}),
			);
		return true;
	}
	store.commit('setCurrentTaskIdForModal', taskId);
	return true;
};
