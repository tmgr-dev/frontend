import { getUser } from '@/actions/tmgr/user';
import alertPlugin from '@/alert';
import { disconnectRealtime, setRealtimeUser } from '@/composable/usePusher';
import components from '@/globalComponents.ts';
import { detectLocale, i18n, setLocale, storedLocale } from '@/i18n';
import { installLocalWorkspaces } from '@/local/install';
import { activeLocalWorkspace } from '@/local/runtime';
import { installRelayAuthSync } from '@/manager/relayAuth';
import { installOnboardingFlow } from '@/onboarding/boot';
import { mask, VueTheMask } from '@/plugins/VueTheMask';
import $axios, { hardLogout, refreshAuthToken } from '@/plugins/axios';
import Selectable from '@/plugins/directives/selectable';
import { startPrivacy } from '@/privacy/boot';
import router from '@/router';
import { startRunnerStore } from '@/runner/store';
import store from '@/store';
import { installTours } from '@/tours/boot';
import { installTourTelemetry } from '@/tours/telemetryAdapter';
import { shouldReloadOnModeChange } from '@/utils/accountModeSwitch';
import { installCloudIdentitySync } from '@/utils/cloudIdentity';
import {
	desktopPlatform,
	desktopWindowLabel,
	installAutoHideScrollbars,
	isDesktopApp,
} from '@/utils/desktop';
import { installDesktopDiagnostics } from '@/utils/desktopDiagnostics';
import { installNativeLocale } from '@/utils/desktopTray';
import { startUpdateChecks } from '@/utils/desktopUpdater';
import { domainEvents, installDomainEvents } from '@/utils/domainEvents';
import { installFileDropGuard } from '@/utils/fileDrag';
import { installFocusSource } from '@/utils/focusSource';
import { findInjectedScripts } from '@/utils/injectedScripts';
import { installLocalUpgrade, markLocalUpgrade } from '@/utils/localUpgrade';
import { requestCache } from '@/utils/requestCache';
import { installRoutineSnapshotInvalidation } from '@/utils/routineSnapshotInvalidation';
import { syncSessionFromStorage } from '@/utils/sessionSync';
import { isDetachedWindowLabel } from '@/utils/taskWindow';
import { setTimeZoneSource } from '@/utils/timezone';
import {
	applyRelayedEvent,
	installWindowEventRelay,
} from '@/utils/windowEventRelay';
import '@fontsource/exo-2/400.css';
import '@fontsource/exo-2/500.css';
import '@fontsource/exo-2/600.css';
import '@fontsource/exo-2/700.css';
import '@fontsource/instrument-serif/400-italic.css';
import '@fontsource/instrument-serif/400.css';
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/500.css';
import { createApp, watch } from 'vue';
import App from './App.vue';

setTimeZoneSource(() => store.getters.userTimeZone);

const profileReady: Promise<unknown> = isDesktopApp()
	? store.dispatch('refreshLocalProfile')
	: Promise.resolve();

if (isDesktopApp()) {
	document.documentElement.classList.add('tauri-desktop');
	const platform = desktopPlatform();
	if (platform) document.documentElement.classList.add(`tauri-${platform}`);
	installAutoHideScrollbars();
	installFileDropGuard(window);
	installLocalWorkspaces($axios, {
		currentUser: () => store.state.user,
		hasSession: () => !!store.state.token?.token,
		accountless: () => store.getters.isLocalOnly,
		ready: () => profileReady,
		profileName: () => store.state.localProfile?.name ?? '',
	});
	installDomainEvents($axios, domainEvents, () => {
		const id = Number(store.getters.currentWorkspaceId);
		return Number.isFinite(id) && id !== 0 ? id : null;
	});
	installRoutineSnapshotInvalidation(domainEvents, requestCache);
	const isMainWindow = desktopWindowLabel() === 'main';
	const isDetachedWindow = isDetachedWindowLabel(desktopWindowLabel());
	if (isMainWindow) startUpdateChecks();
	if (isMainWindow)
		void import('@/local/daySummaryScheduler').then(
			({ startDaySummarySchedule }) => startDaySummarySchedule(),
		);
	if (isMainWindow) {
		void Promise.all([
			import('@/pluginSystem/app'),
			import('@tauri-apps/api/core').then(({ invoke }) =>
				invoke<boolean>('plugins_safe_mode').catch(() => false),
			),
		]).then(([{ installPlugins }, safeMode]) =>
			installPlugins(store, safeMode),
		);
		void import('@/runner/allowReminder').then(({ startAllowReminders }) =>
			startAllowReminders(),
		);
		void import('@/local/localAccess').then(({ installLocalAccess }) =>
			installLocalAccess(store),
		);
		void import('@/utils/quickAddPageRelay').then(
			({ installQuickAddPageHost }) => installQuickAddPageHost(store),
		);
		void import('@/utils/taskWindowBridge').then(({ installTaskWindowHost }) =>
			installTaskWindowHost(router, store),
		);
		void Promise.all([
			import('@/pluginSystem/taskMenuRelay'),
			import('@/pluginSystem/taskMenuItems'),
			import('@/pluginSystem/state'),
		]).then(([relay, menu, state]) =>
			relay.installTaskMenuRelayHost(
				menu.currentTaskMenuItems,
				() => state.pluginState.workspace?.id ?? null,
				async (pluginId, command, taskId, workspaceId) => {
					const host = state.pluginHost();
					if (!host) throw new Error('Plugins are not ready');
					await host.runTaskMenuCommand(pluginId, command, taskId, workspaceId);
				},
				(onChange) =>
					watch(
						() =>
							JSON.stringify([
								state.pluginState.workspace?.id ?? null,
								menu.currentTaskMenuItems(),
							]),
						onChange,
					),
			),
		);
	}
	if (isDetachedWindow) {
		void import('@/pluginSystem/taskMenuRelay').then(
			({ installTaskMenuRelayClient }) =>
				installTaskMenuRelayClient(desktopWindowLabel() as string, () => {
					const id = Number(store.getters.currentWorkspaceId);
					return Number.isSafeInteger(id) && id > 0 ? id : null;
				}),
		);
	}
	if (isMainWindow || isDetachedWindow) {
		const label = desktopWindowLabel() as string;
		void Promise.all([
			import('@tauri-apps/api/event'),
			import('@/utils/taskLinkClicks'),
		]).then(([{ emitTo }, { installTaskLinkClicks, OPEN_APP_LINK_EVENT }]) =>
			installTaskLinkClicks((url) => emitTo('main', OPEN_APP_LINK_EVENT, url)),
		);
		void import('@tauri-apps/api/event').then(({ emit, listen }) =>
			installWindowEventRelay(domainEvents, {
				label,
				emit,
				listen,
				onRelayed: (event) =>
					applyRelayedEvent(event, {
						invalidate: (key) => requestCache.invalidate(key),
						reloadActiveTasks: () =>
							store.commit('incrementReloadActiveTasksKey'),
						deliverTimer: (timer) => {
							const userId = store.state.user?.id;
							if (
								!userId ||
								timer.workspaceId == null ||
								timer.workspaceId >= 0
							)
								return;
							if (activeLocalWorkspace()?.id !== timer.workspaceId) return;
							void import('@/composable/usePusher').then(({ deliverToUser }) =>
								deliverToUser(userId, (h) =>
									timer.type === 'timer.started'
										? h.onTaskCountdownStarted?.(timer.task)
										: h.onTaskCountdownStopped?.(timer.task),
								),
							);
						},
					}),
			}),
		);
		void Promise.all([
			import('@/local/liveUpdates'),
			import('@/composable/usePusher'),
			import('@/actions/tmgr/tasks'),
		]).then(
			([{ installLocalLiveUpdates }, { deliverToWorkspace }, { getTask }]) =>
				installLocalLiveUpdates({
					deliver: deliverToWorkspace,
					fetchTask: async (workspaceId, taskId) =>
						activeLocalWorkspace()?.id === workspaceId ? getTask(taskId) : null,
					invalidate: (key) => requestCache.invalidate(key),
				}),
		);
		void Promise.all([
			import('@/local/externalChanges'),
			import('@/local/runtime'),
			import('@/composable/usePusher'),
			import('@/actions/tmgr/tasks'),
			import('@/actions/tmgr/agentWork'),
			import('@tauri-apps/api/event'),
		]).then(
			async ([
				{ installExternalChanges, EXTERNAL_CHANGE_EVENT },
				runtime,
				{ deliverToWorkspace, deliverToUser },
				{ getTask },
				{ getAgentWork },
				{ listen },
			]) => {
				await runtime.listLocalWorkspaces();
				return installExternalChanges({
					active: () => runtime.activeLocalWorkspace(),
					subscribeActive: runtime.onActiveLocalWorkspaceChange,
					listen: (handler) =>
						listen<{ code: string }>(EXTERNAL_CHANGE_EVENT, (event) =>
							handler(event.payload.code),
						),
					getDb: async (workspace) =>
						(
							await runtime.localContext(workspace as any, {
								id: 0,
								name: '',
								email: '',
							})
						).db,
					fetchTask: async (workspaceId, taskId) =>
						runtime.activeLocalWorkspace()?.id === workspaceId
							? getTask(taskId)
							: null,
					fetchAgentRuns: async (workspaceId, taskId) =>
						runtime.activeLocalWorkspace()?.id === workspaceId
							? (await getAgentWork(taskId)).runs
							: [],
					deliver: deliverToWorkspace,
					deliverToUser: (call) => {
						const userId = store.state.user?.id;
						if (userId) deliverToUser(userId, call);
					},
					invalidate: (key) => requestCache.invalidate(key),
					reloadActiveTasks: () =>
						store.commit('incrementReloadActiveTasksKey'),
				});
			},
		);
	}
} else if (
	typeof Worker !== 'undefined' &&
	typeof crypto !== 'undefined' &&
	!!crypto.subtle
) {
	void import('@/pluginSystem/web').then(({ installWebPlugins }) =>
		installWebPlugins(store),
	);
}

store.commit('setColorScheme', localStorage.getItem('colorScheme'));
store.commit('setTheme', localStorage.getItem('theme') || 'default');

window
	.matchMedia?.('(prefers-color-scheme: dark)')
	.addEventListener?.('change', (event) => {
		store.commit('setSystemPrefersDark', event.matches);
	});

// Another tab rotated the token (or logged out): adopt it here so this tab
// never replays a retired refresh token, and follow an account change or a
// sign-out. setToken re-persists the same value, which fires no storage event
// in this tab and a no-op one in the others.
window.addEventListener('storage', (event) => {
	void syncSessionFromStorage(event, {
		getToken: () => store.state.token,
		getUserId: () => store.state.user?.id,
		commitToken: (token) => store.commit('setToken', token),
		signOut: () => hardLogout({ expired: false }),
		clearInFlight: () => requestCache.clearInFlight(),
		getUser: async () => {
			await getUser();
			await store.dispatch('loadWorkspaces');
		},
		disconnectRealtime,
	});
});

const app = createApp(App);

components.map((component) => app.component(component.name || '', component));
app.component('VueTheMask', VueTheMask);
app.directive('mask', mask);
app.use(Selectable);

const localeReady = setLocale(
	detectLocale({ stored: storedLocale(), browser: navigator.languages ?? [] }),
).catch(() => undefined);

const start = async () => {
	await Promise.all([profileReady, localeReady]);
	if (isDesktopApp() && desktopWindowLabel() === 'main') {
		void startRunnerStore();
		installNativeLocale();
		installCloudIdentitySync(store);
		installRelayAuthSync(
			store,
			import.meta.env.VITE_API_BASE_URL,
			refreshAuthToken,
		);
		if (store.state.localProfile)
			installLocalUpgrade(
				store,
				undefined,
				undefined,
				import.meta.env.VITE_API_BASE_URL,
			);
		watch(
			() => store.getters.accountMode,
			(next, previous) => {
				if (shouldReloadOnModeChange(previous, next)) {
					if (previous === 'local' && next === 'cloud') markLocalUpgrade();
					window.location.assign('/app');
				}
			},
		);
	}
	app.use(i18n);
	app.use(router);
	app.use(store);
	watch(
		() => (store.state.token ? store.state.user?.id : null),
		setRealtimeUser,
		{ immediate: true },
	);
	installTours($axios, store, router);
	installTourTelemetry();
	installOnboardingFlow(store, router);

	alertPlugin({ app });

	if (isDesktopApp()) installDesktopDiagnostics(app, router, store);

	installFocusSource(document);
	// Prerendered docs HTML stays in #app until the lazy docs page is loaded.
	if (/^\/docs(\/|$)/.test(location.pathname))
		await router.isReady().catch(() => undefined);
	app.mount('#app');
	startPrivacy();
	void import('@/telemetry/start').then(({ startTelemetry }) =>
		startTelemetry({ router, accountMode: () => store.getters.accountMode }),
	);
	if (import.meta.env.PROD) {
		try {
			const injected = findInjectedScripts(
				Array.from(document.scripts, (s) =>
					s.getAttribute('src') ? s.src : '',
				),
				location.href,
			);
			// window.console, not console: terser drop_console strips console.* in prod.
			if (injected.length)
				window.console.warn(
					`[tmgr] This page is being modified by third-party software (e.g. antivirus/VPN web protection); injected scripts can slow the app down: ${injected.join(
						', ',
					)}`,
				);
		} catch {
			/* diagnostics must never break boot */
		}
	}
};

void start();

// Pause decorative skeleton animations when this document is not visible.
const updatePageVisibility = () => {
	document.documentElement.dataset.pageHidden = String(document.hidden);
};
updatePageVisibility();
document.addEventListener('visibilitychange', updatePageVisibility);
