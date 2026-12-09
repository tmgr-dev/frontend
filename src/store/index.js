import { getWorkspaces } from '@/actions/tmgr/workspaces';
import { disconnectRealtime } from '@/composable/usePusher';
import { clearPersonaLlmForLogout } from '@/local/personaCache';
import filterModule from '@/store/modules/boardFilters';
import dailyRoutinesModule from '@/store/modules/dailyRoutines';
import featureTogglesModule from '@/store/modules/featureToggles';
import pusherModule from '@/store/modules/pusher';
import routineLabelsModule from '@/store/modules/routineLabels';
import { applyThemeToDocument, isDarkTheme } from '@/theme/applyTheme';
import { isDesktopApp } from '@/utils/desktop';
import { DESKTOP_BAR_DISMISS_KEY } from '@/utils/openDesktopLink';
import { requestCache } from '@/utils/requestCache';
import { isInSecondaryWindow } from '@/utils/taskWindow';
import { browserTimeZone, isValidTimeZone } from '@/utils/timezone';
import { tokenSubject } from '@/utils/tokenSync';
import {
	isKnownWorkspaceId,
	overlayCurrentWorkspace,
	readWorkspaceId,
	resolveWorkspaceId,
	WORKSPACE_LOCAL_KEY,
	WORKSPACE_SESSION_KEY,
	writeWorkspaceId,
} from '@/utils/workspaceContext';
import { createStore } from 'vuex';

const sessionStorageSafe = () => {
	try {
		return sessionStorage;
	} catch {
		return null;
	}
};
const localStorageSafe = () => {
	try {
		return localStorage;
	} catch {
		return null;
	}
};

const rememberClientWorkspaceId = (workspaceId) => {
	writeWorkspaceId(sessionStorageSafe(), WORKSPACE_SESSION_KEY, workspaceId);
	if (workspaceId != null && !isInSecondaryWindow()) {
		writeWorkspaceId(localStorageSafe(), WORKSPACE_LOCAL_KEY, workspaceId);
	}
};

const token = localStorage.getItem('token')
	? JSON.parse(localStorage.getItem('token') || '')
	: null;
const rememberCloudSession = () => {
	try {
		localStorage.setItem('tmgr:cloud-seen', '1');
	} catch {
		return;
	}
};
if (token !== null) rememberCloudSession();

const invalidateWorkspaceScopedCache = () => {
	requestCache.invalidate('categories');
	requestCache.invalidate('statuses');
	requestCache.invalidate('workspace-statuses');
	requestCache.invalidate(/^tasks-status-/);
	requestCache.clearInFlight();
};

const forgetCloudUser = (state, { bump = true } = {}) => {
	if (!(state.user?.id > 0)) return;
	if (bump) state.sessionGeneration++;
	state.user = {};
	state.userSettingsMap = {};
	state.userSettings = { showTooltips: true };
	state.defaultWorkspaceId = null;
	state.clientWorkspaceId = null;
	state.workspaces = [];
	state.workspacesById = {};
	writeWorkspaceId(sessionStorageSafe(), WORKSPACE_SESSION_KEY, null);
	writeWorkspaceId(localStorageSafe(), WORKSPACE_LOCAL_KEY, null);
	requestCache.setContext('guest');
	requestCache.clear();
	if (state.dailyRoutines)
		dailyRoutinesModule.mutations.reset(state.dailyRoutines);
	if (state.routineLabels)
		routineLabelsModule.mutations.reset(state.routineLabels);
};

const state = {
	metaTitle: '',
	token: token,
	// A refresh rotates credentials without replacing the authenticated session.
	sessionGeneration: 0,
	/** @type {import('@/types/store').User | Record<string, never>} */
	user: {},
	colorScheme: localStorage.getItem('colorScheme') || 'system',
	systemPrefersDark:
		typeof window !== 'undefined' &&
		!!window.matchMedia &&
		window.matchMedia('(prefers-color-scheme: dark)').matches,
	theme: localStorage.getItem('theme') || 'default',
	/** @type {number | null} */
	currentTaskIdForModal: null,
	createTaskInProjectCategoryId: null,
	taskStatusId: null,
	showCreatingTaskModal: false,
	taskPrefill: null,
	reloadActiveTasksKey: 0,
	reloadTasksKey: 0,
	createdTaskKey: 0,
	createdTaskData: null,
	deletedTaskKey: 0,
	deletedTaskId: null,
	appRerenderKey: 0,
	workspaceStatuses: [],
	workspaceStatusesById: {},
	/** @type {import('@/types/store').Workspace[]} */
	workspaces: [],
	workspacesById: {},
	defaultWorkspaceId: null,
	// Overlaid onto userSettingsMap['current_workspace'] so existing readers see the tab's workspace.
	clientWorkspaceId: null,
	userSettingsMap: {},
	userSettings: {
		showTooltips: true,
	},
	openModals: 0,
	modalStack: [],
	urlManuallyChanged: false,
	updatedTaskData: null,
	updatedTaskKey: 0,
	aiPanelOpen: false,
	pagesEvent: null,
	/** @type {import('@/utils/localProfile').LocalProfile | null} */
	localProfile: null,
};

const detectFreshInstall = async (state, storage, firstRun) => {
	let hadProfile = !!state.localProfile;
	if (!hadProfile) {
		try {
			const { loadLocalProfile } = await import('@/utils/localProfile');
			hadProfile = !!(await loadLocalProfile());
		} catch {
			hadProfile = true;
		}
	}
	let workspaceCount = Infinity;
	try {
		const { invoke } = await import('@tauri-apps/api/core');
		const list = await invoke('local_workspaces_list');
		if (Array.isArray(list)) workspaceCount = list.length;
	} catch {
		workspaceCount = Infinity;
	}
	return (
		!!storage &&
		firstRun.isFreshLocalInstall(
			firstRun.freshInstallFacts(storage, hadProfile, workspaceCount),
		)
	);
};

const getters = {
	isLoggedIn: (state) => state.token !== null,
	accountMode: (state) => {
		if (state.token !== null) return 'cloud';
		return isDesktopApp() && state.localProfile ? 'local' : 'none';
	},
	canUseApp: (state, getters) => getters.accountMode !== 'none',
	isLocalOnly: (state, getters) => getters.accountMode === 'local',
	workspaceById: (state) => (id) => state.workspacesById[id],
	workspaceStatusById: (state) => (id) => state.workspaceStatusesById[id],
	userSettingByKey: (state) => (key) => state.userSettingsMap[key],
	userTimeZone: (state) => {
		const saved = state.userSettingsMap['timezone']?.value;
		return isValidTimeZone(saved) ? saved : browserTimeZone() || 'UTC';
	},
	currentWorkspaceId: (state) => {
		return state.userSettingsMap['current_workspace']?.value || null;
	},
	defaultWorkspaceId: (state) => state.defaultWorkspaceId,
	currentWorkspace: (state, getters) => {
		const workspaceId = getters.currentWorkspaceId;
		return workspaceId ? state.workspacesById[workspaceId] : null;
	},
	isDarkTheme: (state) =>
		isDarkTheme(state.theme, state.colorScheme, state.systemPrefersDark),
};

const mutations = {
	setMetaTitle(state, title) {
		state.metaTitle = title;
	},
	setWorkspaceStatuses(state, data) {
		if (Array.isArray(data)) {
			state.workspaceStatuses = data;
			state.workspaceStatusesById = data.reduce((acc, status) => {
				if (status && status.id) {
					acc[status.id] = status;
				}
				return acc;
			}, {});
		} else {
			state.workspaceStatuses = Object.values(data);
			state.workspaceStatusesById = data;
		}
	},
	setWorkspaces(state, workspaces) {
		if (Array.isArray(workspaces)) {
			state.workspaces = workspaces;
			state.workspacesById = workspaces.reduce((acc, workspace) => {
				if (workspace && workspace.id) {
					acc[workspace.id] = workspace;
				}
				return acc;
			}, {});
		} else {
			state.workspaces = Object.values(workspaces);
			state.workspacesById = workspaces;
		}

		// setUser may have trusted a stored id before the list loaded.
		if (
			state.clientWorkspaceId != null &&
			!isKnownWorkspaceId(state.clientWorkspaceId, state.workspaces)
		) {
			state.clientWorkspaceId = resolveWorkspaceId({
				sessionWorkspaceId: readWorkspaceId(
					sessionStorageSafe(),
					WORKSPACE_SESSION_KEY,
				),
				lastWorkspaceId: readWorkspaceId(
					localStorageSafe(),
					WORKSPACE_LOCAL_KEY,
				),
				defaultWorkspaceId: state.defaultWorkspaceId,
				workspaces: state.workspaces,
			});
			rememberClientWorkspaceId(state.clientWorkspaceId);
			if (Array.isArray(state.user?.settings)) {
				state.user.settings = overlayCurrentWorkspace(
					state.user.settings,
					state.clientWorkspaceId ?? state.defaultWorkspaceId,
				);
				state.userSettingsMap = state.user.settings.reduce((acc, setting) => {
					if (setting?.key) acc[setting.key] = setting;
					return acc;
				}, {});
			}
			requestCache.setContext(
				`${state.user?.id || 'guest'}:${state.clientWorkspaceId ?? ''}`,
			);
			invalidateWorkspaceScopedCache();
		}
	},
	updateSingleTask(state, task) {
		state.updatedTaskData = task;
		state.updatedTaskKey = (state.updatedTaskKey || 0) + 1;
	},
	// A task was created / deleted locally: the board and the list patch that one card
	// instead of reloading everything (TM-202).
	taskCreated(state, task) {
		state.createdTaskData = task;
		state.createdTaskKey = (state.createdTaskKey || 0) + 1;
	},
	taskDeleted(state, taskId) {
		state.deletedTaskId = taskId;
		state.deletedTaskKey = (state.deletedTaskKey || 0) + 1;
	},
	setLocalProfile(state, profile) {
		state.localProfile = profile ?? null;
	},
	setToken(state, token) {
		const flipped = (state.token == null) !== (token == null);
		if (flipped) {
			state.sessionGeneration++;
			localStorageSafe()?.removeItem(DESKTOP_BAR_DISMISS_KEY);
		}
		if (state.token != null && token == null) {
			forgetCloudUser(state, { bump: false });
		} else if (token != null) {
			const subject = tokenSubject(token);
			if (subject != null && state.user?.id > 0 && state.user.id !== subject) {
				forgetCloudUser(state, { bump: !flipped });
				disconnectRealtime();
			}
		}
		if (token == null) {
			disconnectRealtime();
			state.pusher?.pusherBeamsClient?.stop?.();
			if (state.pusher) state.pusher.pusherBeamsUserId = null;
			requestCache.setContext('guest');
			requestCache.clear();
			localStorage.removeItem('token');
		} else {
			localStorage.setItem('token', JSON.stringify(token));
			rememberCloudSession();
		}

		state.token = token;
	},
	setUser(state, user) {
		const subject = tokenSubject(state.token);
		if (subject != null && user?.id > 0 && user.id !== subject) return;
		if (state.token == null && user?.id > 0) return;
		if (state.user?.id !== user?.id) {
			state.sessionGeneration++;
			requestCache.clear();
			if (state.dailyRoutines)
				dailyRoutinesModule.mutations.reset(state.dailyRoutines);
			if (state.routineLabels)
				routineLabelsModule.mutations.reset(state.routineLabels);
			// A cross-tab token swap skips the logout action.
			state.defaultWorkspaceId = null;
			state.clientWorkspaceId = null;
		}
		const previousWorkspaceId =
			state.userSettingsMap['current_workspace']?.value || null;
		const nextUser = { ...user };
		if (Array.isArray(nextUser.settings)) {
			const previousSettingsById = Array.isArray(state.user?.settings)
				? state.user.settings.reduce((acc, setting) => {
						if (setting?.id) {
							acc[setting.id] = setting;
						}
						return acc;
					}, {})
				: {};

			nextUser.settings = nextUser.settings.map((setting) => {
				if (setting?.key || !setting?.id || !previousSettingsById[setting.id]) {
					return setting;
				}
				return {
					...previousSettingsById[setting.id],
					...setting,
				};
			});

			// Negative = desktop local workspace overlaid by local/install.ts, never the default.
			const rawWorkspaceSetting = nextUser.settings.find(
				(setting) => setting?.key === 'current_workspace',
			);
			const rawWorkspaceId =
				rawWorkspaceSetting?.value != null
					? Number(rawWorkspaceSetting.value)
					: null;
			if (rawWorkspaceId != null && rawWorkspaceId >= 0) {
				state.defaultWorkspaceId = rawWorkspaceId;
			}

			if (state.clientWorkspaceId == null) {
				state.clientWorkspaceId = resolveWorkspaceId({
					sessionWorkspaceId: readWorkspaceId(
						sessionStorageSafe(),
						WORKSPACE_SESSION_KEY,
					),
					lastWorkspaceId: readWorkspaceId(
						localStorageSafe(),
						WORKSPACE_LOCAL_KEY,
					),
					defaultWorkspaceId: state.defaultWorkspaceId,
					workspaces: state.workspaces,
				});
			}

			nextUser.settings = overlayCurrentWorkspace(
				nextUser.settings,
				state.clientWorkspaceId ?? state.defaultWorkspaceId,
			);
		}

		state.user = nextUser;
		if (user && user.settings && Array.isArray(user.settings)) {
			state.userSettingsMap = state.user.settings.reduce((acc, setting) => {
				if (setting?.key) {
					acc[setting.key] = setting;
				}
				return acc;
			}, {});
		}

		const nextWorkspaceId =
			state.userSettingsMap['current_workspace']?.value || null;
		requestCache.setContext(
			`${state.user?.id || 'guest'}:${nextWorkspaceId || ''}`,
		);
		if (
			previousWorkspaceId &&
			nextWorkspaceId &&
			Number(previousWorkspaceId) !== Number(nextWorkspaceId)
		) {
			invalidateWorkspaceScopedCache();
		}
	},
	incrementReloadTasksKey(state) {
		state.reloadTasksKey++;
	},
	incrementReloadActiveTasksKey(state) {
		state.reloadActiveTasksKey++;
	},
	setCurrentTaskIdForModal(state, taskId) {
		state.currentTaskIdForModal = taskId;
	},
	setShowCreatingTaskModal(state, statusId) {
		state.showCreatingTaskModal = true;
		state.taskStatusId = statusId;
	},
	setTaskPrefill(state, prefill) {
		state.taskPrefill = prefill;
	},
	createTaskInProjectCategoryId(state, { projectCategoryId, statusId }) {
		state.taskStatusId = statusId;
		state.currentTaskIdForModal = null;
		state.createTaskInProjectCategoryId = projectCategoryId;
		state.showCreatingTaskModal = true;
	},
	setColorScheme(state, colorScheme) {
		const normalized =
			colorScheme === 'dark'
				? 'dark'
				: colorScheme === 'system' || colorScheme == null
					? 'system'
					: 'default';
		state.userSettings.colorScheme = normalized;
		state.colorScheme = normalized;
		localStorage.setItem('colorScheme', normalized);
		applyThemeToDocument(state.theme, normalized);
	},
	setSystemPrefersDark(state, prefersDark) {
		state.systemPrefersDark = prefersDark;
		applyThemeToDocument(state.theme, state.colorScheme);
	},
	setTheme(state, theme) {
		const normalized = theme || 'default';
		state.theme = normalized;
		localStorage.setItem('theme', normalized);
		applyThemeToDocument(normalized, state.colorScheme);
	},
	setThemeToSystem(state) {
		state.theme = 'default';
		state.colorScheme = 'system';
		applyThemeToDocument('default', state.colorScheme);
	},
	closeTaskModal(state) {
		// Instead of using history.back() which can cause navigation issues,
		// simply reset state flags and let the modal close naturally
		state.urlManuallyChanged = false;
		state.currentTaskIdForModal = null;
		state.createTaskInProjectCategoryId = null;
		state.showCreatingTaskModal = false;
		state.taskPrefill = null;
	},
	setUserTimeZone(state, timezone) {
		const existing = state.userSettingsMap['timezone'];
		const setting = existing
			? { ...existing, value: timezone }
			: { key: 'timezone', name: 'Timezone', value: timezone };
		state.userSettingsMap = { ...state.userSettingsMap, timezone: setting };
		if (existing && Array.isArray(state.user?.settings)) {
			state.user = {
				...state.user,
				settings: state.user.settings.map((s) =>
					s.key === 'timezone' ? setting : s,
				),
			};
		}
	},
	setUserSettings(state, settings) {
		state.userSettings = settings;
	},
	openModal(state) {
		state.openModals++;
	},
	closeModal(state) {
		state.openModals--;
	},
	resetOpenModals(state) {
		state.openModals = 0;
	},
	pushModalToStack(state, modalId) {
		if (!state.modalStack.includes(modalId)) {
			state.modalStack.push(modalId);
		}
	},
	removeModalFromStack(state, modalId) {
		const index = state.modalStack.indexOf(modalId);
		if (index > -1) {
			state.modalStack.splice(index, 1);
		}
	},
	clearModalStack(state) {
		state.modalStack = [];
	},
	rerenderApp(state) {
		state.appRerenderKey++;
	},
	pagesEvent(state, { type, page }) {
		state.pagesEvent = { type, page, seq: (state.pagesEvent?.seq ?? 0) + 1 };
	},
	updateUserWorkspaceSetting(state, { workspaceId }) {
		state.clientWorkspaceId = workspaceId != null ? Number(workspaceId) : null;
		rememberClientWorkspaceId(state.clientWorkspaceId);
		requestCache.setContext(
			`${state.user?.id || 'guest'}:${workspaceId || ''}`,
		);
		const previousWorkspaceId =
			state.userSettingsMap['current_workspace']?.value || null;
		if (state.user && state.user.settings) {
			const settingIndex = state.user.settings.findIndex(
				(s) => s.key === 'current_workspace',
			);
			if (settingIndex !== -1) {
				state.user.settings[settingIndex] = {
					...state.user.settings[settingIndex],
					value: workspaceId,
				};
			}
			if (state.userSettingsMap['current_workspace']) {
				state.userSettingsMap['current_workspace'] = {
					...state.userSettingsMap['current_workspace'],
					value: workspaceId,
				};
			}
		}
		if (
			previousWorkspaceId &&
			workspaceId &&
			Number(previousWorkspaceId) !== Number(workspaceId)
		) {
			invalidateWorkspaceScopedCache();
		}
	},
	setAiPanelOpen(state, value) {
		state.aiPanelOpen = !!value;
	},
	toggleAiPanel(state) {
		state.aiPanelOpen = !state.aiPanelOpen;
	},
};

const actions = {
	logout({ commit, state }) {
		// Only the session dies: UI prefs (colorScheme, sidebarExpanded,
		// preferred_editor, …) survive, but per-user data must not leak to
		// the next account on a shared browser.
		const userId = state.user?.id;
		if (isDesktopApp() && userId > 0) {
			clearPersonaLlmForLogout(userId).catch(async (error) => {
				console.error(
					'[auth] failed to clear persona LLM data on logout',
					error,
				);
				try {
					const log = await import('@tauri-apps/plugin-log');
					await log.error(
						`[auth] failed to clear persona LLM data on logout: ${error?.message ?? error}`,
					);
				} catch {
					/* logging must never break logout */
				}
			});
		}
		disconnectRealtime();
		state.pusher?.pusherBeamsClient?.stop?.();
		commit('setPusherBeamsUserId', null);
		commit('setToken', null);
		commit('dailyRoutines/reset');
		commit('routineLabels/reset');
		commit('setAiPanelOpen', false);
		localStorage.removeItem('newTaskWithCheckpoints');
		Object.keys(localStorage)
			.filter(
				(key) =>
					key.startsWith('pomo-enabled-') ||
					key.startsWith('tmgr:last-task-settings:'),
			)
			.forEach((key) => localStorage.removeItem(key));
		localStorage.removeItem('theme');
		localStorage.removeItem('colorScheme');
		commit('setThemeToSystem');
		writeWorkspaceId(sessionStorageSafe(), WORKSPACE_SESSION_KEY, null);
		writeWorkspaceId(localStorageSafe(), WORKSPACE_LOCAL_KEY, null);
		state.defaultWorkspaceId = null;
		state.clientWorkspaceId = null;
		requestCache.clear();
	},

	async refreshLocalProfile({ commit }) {
		try {
			const { loadLocalProfile } = await import('@/utils/localProfile');
			commit('setLocalProfile', (await loadLocalProfile()) ?? null);
		} catch (error) {
			console.error('Failed to read the local profile', error);
			commit('setLocalProfile', null);
		}
	},

	async startWithoutAccount({ commit, state }, { name } = {}) {
		const { createLocalProfile } = await import('@/utils/localProfile');
		const runtime = await import('@/local/runtime');
		const firstRun = await import('@/onboarding/localFirstRun');
		const storage = localStorageSafe();
		const fresh = await detectFreshInstall(state, storage, firstRun);
		if (!fresh && storage) firstRun.clearFreshMarker(storage);
		const profile = await createLocalProfile(name);
		let first = runtime.firstRealWorkspace(
			await runtime.listLocalWorkspaces(true),
		);
		if (!first) first = await runtime.createLocalWorkspace('My workspace');
		runtime.setActiveLocalWorkspace(first);
		if (fresh) firstRun.writeFreshMarker(storage, first.code, new Date());
		commit('setLocalProfile', profile);
		const { default: router } = await import('@/router');
		await router.push('/app');
	},

	async startFreshInstall({ commit, state }) {
		const storage = localStorageSafe();
		const firstRun = await import('@/onboarding/localFirstRun');
		const { hasCloudSeen, hasRunBefore } = await import('@/utils/cloudSeen');
		if (!storage || hasCloudSeen(storage) || hasRunBefore(storage))
			return false;
		if (!(await detectFreshInstall(state, storage, firstRun))) return false;
		const { createLocalProfile } = await import('@/utils/localProfile');
		const runtime = await import('@/local/runtime');
		const { createDemoWorkspace } = await import('@/local/demoApi');
		const { rememberDemoOfferAnswer } = await import('@/local/demoOffer');
		const { setGhostStage } = await import('@/onboarding/ghostStage');
		const profile = await createLocalProfile();
		let mine = runtime.firstRealWorkspace(
			await runtime.listLocalWorkspaces(true),
		);
		if (!mine) mine = await runtime.createLocalWorkspace('My workspace');
		let demo = null;
		try {
			demo = await createDemoWorkspace();
		} catch (error) {
			console.error('demo workspace failed, starting without it', error);
		}
		if (demo) {
			runtime.setActiveLocalWorkspace(demo);
			firstRun.writeFreshMarker(storage, demo.code, new Date(), 'demo');
			setGhostStage('watch');
			rememberDemoOfferAnswer(storage, 'watched');
		} else {
			runtime.setActiveLocalWorkspace(mine);
			firstRun.writeFreshMarker(storage, mine.code, new Date());
		}
		commit('setLocalProfile', profile);
		const { default: router } = await import('@/router');
		await router.push('/app');
		return true;
	},

	async loadWorkspaces({ commit, state }) {
		const sessionGeneration = state.sessionGeneration;
		const userId = state.user?.id;
		try {
			const workspaces = await getWorkspaces();
			if (
				state.sessionGeneration === sessionGeneration &&
				state.user?.id === userId
			)
				commit('setWorkspaces', workspaces);
			return workspaces;
		} catch (error) {
			console.error('Error loading workspaces:', error);
			return [];
		}
	},
};

const modules = {
	pusher: pusherModule,
	filter: filterModule,
	featureToggles: featureTogglesModule,
	dailyRoutines: dailyRoutinesModule,
	routineLabels: routineLabelsModule,
};

export default createStore({
	state,
	getters,
	mutations,
	actions,
	modules,
});
