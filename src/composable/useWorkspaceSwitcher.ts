import { getUserFeatureToggles } from '@/actions/tmgr/featureToggles';
import {
	getUser,
	getUserSettings,
	updateUserSettingsV2,
	User,
} from '@/actions/tmgr/user.ts';
import {
	exitWorkspace,
	getWorkspaces,
	Workspace,
} from '@/actions/tmgr/workspaces.ts';
import { canLeaveWorkspace as canLeaveWorkspaceFor } from '@/components/general/workspaceLeave';
import { t } from '@/i18n';
import { openMoveDialog } from '@/local/moveToCloud/ui';
import store from '@/store';
import { withBoardView } from '@/utils/boardViewQuery';
import { syncActiveLocalWorkspace } from '@/utils/localWorkspaceSync';
import { requestCache } from '@/utils/requestCache';
import { serverMessageFrom } from '@/utils/serverError';
import {
	inject,
	InjectionKey,
	onBeforeMount,
	onBeforeUnmount,
	provide,
	ref,
	watch,
} from 'vue';
import { useRoute, useRouter } from 'vue-router';

const CATEGORY_PAGES = [
	'WorkspaceCategory',
	'WorkspaceCategoryChildren',
	'WorkspaceCategoryCreateInCategory',
];

function createWorkspaceSwitcher() {
	const route = useRoute();
	const router = useRouter();

	const user = ref<User>((store.state.user || {}) as User);
	const workspaces = ref<Workspace[]>(store.state.workspaces || []);
	const showExitConfirm = ref(false);
	const workspaceToExit = ref<Workspace | null>(null);

	const activeWorkspace = ref(workspaces.value[0]);

	const sidebarPending = ref(false),
		sidebarError = ref<string | null>(null);
	let sidebarDisposed = false,
		sidebarRequest = 0,
		sidebarBooting = 0;
	onBeforeUnmount(() => {
		sidebarDisposed = true;
		++sidebarRequest;
	});
	async function loadSidebar() {
		if (!store.getters.canUseApp) return;
		// Mounts before the router guard resolves the tab's workspace; the batch below reports getUser failures.
		let userJustLoaded = false;
		sidebarBooting++;
		try {
			if (!store.state.user?.id) {
				await getUser().catch(() => {});
				userJustLoaded = !!store.state.user?.id;
			}
			if (!store.state.workspaces?.length)
				await store.dispatch('loadWorkspaces');
		} finally {
			sidebarBooting--;
		}
		const request = ++sidebarRequest;
		const context =
			String(store.state.user?.id) +
			':' +
			String(
				store.state.user?.settings?.find(
					(s: any) => s.key === 'current_workspace',
				)?.value,
			);
		const current = () =>
			!sidebarDisposed &&
			request === sidebarRequest &&
			context ===
				String(store.state.user?.id) +
					':' +
					String(
						store.state.user?.settings?.find(
							(s: any) => s.key === 'current_workspace',
						)?.value,
					);
		sidebarPending.value = true;
		sidebarError.value = null;
		const results = await Promise.allSettled([
			(userJustLoaded
				? Promise.resolve(store.state.user as any)
				: getUser()
			).then((data) => {
				if (current()) user.value = data;
			}),
			getWorkspaces().then((data) => {
				if (current()) workspaces.value = data;
			}),
			getUserFeatureToggles().then((data) => {
				if (current()) store.commit('featureToggles/setUserToggles', data);
			}),
		]);
		if (!current()) return;
		const id = store.state.user?.settings?.find(
			(s) => s.key === 'current_workspace',
		)?.value;
		activeWorkspace.value = workspaces.value.find(
			(w) => w.id == id,
		) as Workspace;
		if (results.some((result) => result.status === 'rejected'))
			sidebarError.value = t('nav.sidebar.loadFailed');
		try {
			if (activeWorkspace.value?.id) {
				await store.dispatch(
					'featureToggles/fetchWorkspaceModules',
					activeWorkspace.value.id,
				);
			}
		} catch {
			if (current()) sidebarError.value = t('nav.sidebar.featuresFailed');
		} finally {
			if (current()) sidebarPending.value = false;
		}
	}
	onBeforeMount(loadSidebar);
	watch(
		() =>
			store.state.user?.settings?.find(
				(s: any) => s.key === 'current_workspace',
			)?.value,
		() => {
			if (sidebarBooting) return;
			void loadSidebar();
		},
	);

	// A rename or colour change commits to the store; store items win, the sidebar keeps its own membership.
	watch(
		() => store.state.workspaces,
		() => {
			const byId = store.state.workspacesById as Record<number, Workspace>;
			workspaces.value = workspaces.value.map(
				(workspace) => byId[workspace.id] ?? workspace,
			);
			const id = activeWorkspace.value?.id;
			const same = workspaces.value.find((workspace) => workspace.id === id);
			if (same) activeWorkspace.value = same;
		},
	);

	// Watch for changes to the current workspace in the store
	watch(
		() => store.state.user?.settings,
		(newSettings) => {
			if (newSettings && workspaces.value.length > 0) {
				const currentWorkspaceId = newSettings.find(
					(setting: any) => setting.key === 'current_workspace',
				)?.value;

				if (currentWorkspaceId) {
					const newActiveWorkspace = workspaces.value.find(
						(workspace: Workspace) =>
							Number(workspace.id) === Number(currentWorkspaceId),
					);

					if (
						newActiveWorkspace &&
						activeWorkspace.value?.id !== newActiveWorkspace.id
					) {
						console.log(
							`Updating active workspace in sidebar from ${activeWorkspace.value?.name} to ${newActiveWorkspace.name}`,
						);
						activeWorkspace.value = newActiveWorkspace;
					}
				}
			}
		},
		{ deep: true },
	);

	// Also watch for app rerenders
	watch(
		() => store.state.appRerenderKey,
		async () => {
			if (store.getters.canUseApp && workspaces.value.length > 0) {
				// Re-check the current workspace from settings
				const currentWorkspaceId = store.state.user?.settings?.find(
					(setting: any) => setting.key === 'current_workspace',
				)?.value;

				if (currentWorkspaceId) {
					const newActiveWorkspace = workspaces.value.find(
						(workspace: Workspace) =>
							Number(workspace.id) === Number(currentWorkspaceId),
					);

					if (newActiveWorkspace) {
						activeWorkspace.value = newActiveWorkspace;
					}
				}
			}
		},
	);

	const setActiveWorkspace = async (workspace: Workspace) => {
		await router.isReady();
		const sourceCode = route.params.workspace_code;
		const sourceWorkspace = sourceCode
			? workspaces.value.find((item) => item.code === sourceCode)
			: activeWorkspace.value;
		const clearBoardFilters =
			(route.name === 'WorkspaceBoard' || route.name === 'FallbackBoard') &&
			(!sourceWorkspace || sourceWorkspace.is_local) &&
			!workspace.is_local;
		// Update UI immediately
		activeWorkspace.value = workspace;

		try {
			let nextWorkspaceRoute: {
				path: string;
				query: typeof route.query;
				hash: string;
			} | null = null;
			const currentPath = window.location.pathname;
			const pathParts = currentPath.split('/');

			if (clearBoardFilters) {
				await router.replace({
					path: '/' + workspace.code + '/board',
					query: withBoardView(route.query, {}),
					hash: route.hash,
				});
				store.commit('rerenderApp');
				return;
			}
			if (CATEGORY_PAGES.includes(String(route.name))) {
				nextWorkspaceRoute = {
					path: `/${workspace.code}/categories`,
					query: {},
					hash: '',
				};
			} else if (pathParts.length > 1 && route.params.workspace_code) {
				pathParts[1] = workspace.code;
				const newPath = pathParts.join('/');

				if (newPath !== route.fullPath) {
					nextWorkspaceRoute = {
						path: newPath,
						query: route.query,
						hash: route.hash,
					};
				}
			}

			if (workspace.is_local) {
				// local/install.ts activates it and keeps the server default untouched.
				const settingsWithUpdatedWorkspace = user.value?.settings
					.filter((setting) => setting.key === 'current_workspace')
					.map((setting) => ({ id: setting.id, value: workspace.id }));
				const updatedUser = await updateUserSettingsV2(
					settingsWithUpdatedWorkspace,
				);
				store.commit('setUser', updatedUser);
			} else {
				await syncActiveLocalWorkspace(workspace.id);
			}

			store.commit('updateUserWorkspaceSetting', {
				workspaceId: workspace.id,
			});

			// Load feature toggles for new workspace
			await store.dispatch('featureToggles/loadWorkspaceToggles', workspace.id);

			if (nextWorkspaceRoute) {
				await router.replace(nextWorkspaceRoute);
			}

			// Trigger UI updates
			store.commit('rerenderApp');
		} catch (error) {
			console.error('Failed to update workspace:', error);
			// If there's an error, fall back to page reload
			document.location.reload();
		}
	};

	const handleExitWorkspace = (workspace: Workspace, event: Event) => {
		event.stopPropagation();
		workspaceToExit.value = workspace;
		showExitConfirm.value = true;
	};

	const confirmExitWorkspace = async () => {
		if (!workspaceToExit.value) return;

		try {
			await exitWorkspace(workspaceToExit.value.id);
			await getUserSettings();
			window.location.reload();
		} catch (error) {
			console.error('Failed to exit workspace:', error);
			alert(serverMessageFrom(error, t('nav.sidebar.exitFailed')));
		} finally {
			showExitConfirm.value = false;
			workspaceToExit.value = null;
		}
	};

	const cancelExitWorkspace = () => {
		showExitConfirm.value = false;
		workspaceToExit.value = null;
	};

	const showLocalDialog = ref(false);
	const localName = ref('');
	const localError = ref('');
	const creatingLocal = ref(false);

	const openLocalWorkspaceDialog = () => {
		localName.value = '';
		localError.value = '';
		showLocalDialog.value = true;
	};

	const createLocalWorkspaceFromDialog = async () => {
		const name = localName.value.trim();
		if (!name || creatingLocal.value) return;
		creatingLocal.value = true;
		localError.value = '';
		try {
			const { createLocalWorkspace } = await import('@/local/runtime');
			const created = await createLocalWorkspace(name);
			requestCache.invalidate('workspaces');
			workspaces.value = await getWorkspaces(false);
			await store.dispatch('loadWorkspaces');
			showLocalDialog.value = false;
			const workspace = workspaces.value.find((w) => w.id === created.id);
			if (workspace) await setActiveWorkspace(workspace);
		} catch (error) {
			localError.value = String(error);
		} finally {
			creatingLocal.value = false;
		}
	};

	const runLocalAction = async (action: 'reveal' | 'export') => {
		try {
			const runtime = await import('@/local/runtime');
			if (action === 'reveal') await runtime.revealLocalWorkspace();
			else await runtime.exportLocalWorkspace(store.state.user?.name ?? '');
		} catch (error) {
			console.error(`Local workspace ${action} failed`, error);
		}
	};

	const moveToCloud = async () => {
		const { activeLocalWorkspace } = await import('@/local/runtime');
		const workspace = activeLocalWorkspace();
		if (workspace) openMoveDialog(workspace.code);
	};

	const canLeaveWorkspace = (workspace: Workspace) =>
		canLeaveWorkspaceFor(workspace, store.state.user?.id);

	return {
		user,
		workspaces,
		activeWorkspace,
		sidebarPending,
		sidebarError,
		loadSidebar,
		setActiveWorkspace,
		showExitConfirm,
		workspaceToExit,
		handleExitWorkspace,
		confirmExitWorkspace,
		cancelExitWorkspace,
		canLeaveWorkspace,
		showLocalDialog,
		localName,
		localError,
		creatingLocal,
		openLocalWorkspaceDialog,
		createLocalWorkspaceFromDialog,
		runLocalAction,
		moveToCloud,
	};
}

export type WorkspaceSwitcher = ReturnType<typeof createWorkspaceSwitcher>;

const workspaceSwitcherKey: InjectionKey<WorkspaceSwitcher> =
	Symbol('workspaceSwitcher');

export function useWorkspaceSwitcher(): WorkspaceSwitcher {
	const switcher = createWorkspaceSwitcher();
	provide(workspaceSwitcherKey, switcher);
	return switcher;
}

export function injectWorkspaceSwitcher(): WorkspaceSwitcher {
	const switcher = inject(workspaceSwitcherKey);
	if (!switcher) throw new Error('useWorkspaceSwitcher() was not called');
	return switcher;
}
