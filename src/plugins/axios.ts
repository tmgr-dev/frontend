import { currentLocale } from '@/i18n';
import store from '@/store';
import { isAbortError, reportApiError } from '@/utils/apiError';
import {
	handleUnauthorizedResponse,
	readStoredTokenSafe,
	withCrossTabLockFallback,
} from '@/utils/authRetry';
import { desktopWindowLabel, isDesktopApp } from '@/utils/desktop';
import {
	createFeatureDisabledNotifier,
	showFeatureDisabledToast,
} from '@/utils/featureDisabledNotice';
import {
	moduleGateBlocks,
	moduleOffError,
	workspaceIdInUrl,
} from '@/utils/moduleRequestGate';
import { markSessionExpired } from '@/utils/sessionExpiry';
import { isSocialCallbackPath } from '@/utils/sessionGuards';
import {
	SOURCE_INSTANCE_HEADER,
	SOURCE_INSTANCE_ID,
} from '@/utils/sourceInstance';
import { isDetachedWindowLabel } from '@/utils/taskWindow';
import { createTokenRefresher } from '@/utils/tokenRefresher';
import { shouldAttachWorkspaceHeader } from '@/utils/workspaceContext';
import axios from 'axios';

const API_BASE_URL = import.meta.env.VITE_API_BASE_URL;
const API_TIMEOUT = 30000;

const $axios = axios.create({
	baseURL: API_BASE_URL,
	timeout: API_TIMEOUT,
	headers: {
		common: {
			// Authorization is attached per request by the interceptor below; reading
			// store here at module scope would join the store → actions → axios import cycle.
			'X-Requested-With': 'XMLHttpRequest',
			'Cache-Control': 'no-cache',
			Pragma: 'no-cache',
			Expires: '0',
		},
	},
});

const notifyFeatureDisabled = createFeatureDisabledNotifier(
	showFeatureDisabledToast,
	Date.now,
	(key) => store.getters['featureToggles/moduleEntry'](key)?.name,
	() => {
		const id = store.getters.currentWorkspaceId;
		if (id != null) {
			void store.dispatch('featureToggles/fetchWorkspaceModules', id);
		}
	},
);

// Every tab persists the envelope under the same key, so storage (not this
// tab's Vuex copy) is the source of truth for the refresh token: another tab
// may have rotated it while this one was throttled in the background.
const readStoredToken = () =>
	readStoredTokenSafe(
		typeof localStorage !== 'undefined' ? localStorage : null,
		store.state.token ?? null,
	);

// One refresh at a time across tabs; if Web Locks is unavailable or acquisition
// rejects, fall back to the per-tab single-flight inside the refresher.
const withCrossTabLock = <T>(fn: () => Promise<T>): Promise<T> =>
	withCrossTabLockFallback(
		typeof navigator !== 'undefined' ? navigator.locks : null,
		'tmgr-token-refresh',
		fn,
	);

// Bare axios (not $axios): the refresh call must bypass the 401 interceptor
// below, or a rejected refresh would recurse into itself.
const refreshAuthToken = createTokenRefresher({
	readStored: readStoredToken,
	currentAccessToken: () => store.state.token?.token,
	withLock: withCrossTabLock,
	post: (refreshToken) =>
		axios
			.post(
				'auth/refresh',
				{ refreshToken },
				{
					baseURL: API_BASE_URL,
					timeout: API_TIMEOUT,
					headers: isDesktopApp()
						? { 'X-Tmgr-Client': 'desktop-app' }
						: undefined,
				},
			)
			.then(({ data: { data } }) => data),
	onSuccess: (envelope) => store.commit('setToken', envelope),
});

const hardLogout = async ({ expired = true } = {}) => {
	if (store.getters.isLocalOnly) {
		return;
	}
	// The social OAuth callback page owns its session: it exchanges the code,
	// sets the fresh token and navigates itself. A 401 from a boot-time call
	// (guest or stale token) must neither wipe that token nor navigate away
	// mid-exchange — SocialiteProxy handles its own failure path.
	if (isSocialCallbackPath(window.location.pathname)) {
		return;
	}
	if (isDetachedWindowLabel(desktopWindowLabel())) {
		const { getCurrentWindow } = await import('@tauri-apps/api/window');
		await getCurrentWindow().close();
		return;
	}
	if (isDesktopApp()) {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			await invoke('screen_show', { screen: 'tasks' });
		} catch {}
	}
	if (expired && store.state.token) {
		markSessionExpired();
	}
	await store.dispatch('logout');
	const { default: router } = await import('@/router');
	router.push({ name: 'Login' }).catch(() => {});
};

$axios.interceptors.request.use(
	async (config) => {
		const blockedModule = await moduleGateBlocks(config.method, config.url, {
			entryFor: () => store.getters['featureToggles/moduleEntry'],
			sameWorkspace: () => {
				const urlWorkspace = workspaceIdInUrl(config.url);
				return (
					urlWorkspace == null ||
					urlWorkspace === String(store.getters.currentWorkspaceId)
				);
			},
			modulesKnown: () => !!store.getters['featureToggles/modulesKnown'],
			loadModules: () =>
				store.dispatch('featureToggles/ensureWorkspaceModules'),
		});
		if (blockedModule) {
			throw moduleOffError(config, blockedModule);
		}
		if (config.headers) config.headers['X-Tmgr-Lang'] = currentLocale();
		const token = store.state.token?.token;
		if (token && config.headers) {
			config.headers.Authorization = `Bearer ${token}`;
		}
		const workspaceId = store.getters.currentWorkspaceId;
		if (
			config.headers &&
			config.headers['X-Workspace-Id'] == null &&
			shouldAttachWorkspaceHeader(
				workspaceId != null ? Number(workspaceId) : null,
				store.state.workspaces,
			)
		) {
			config.headers['X-Workspace-Id'] = String(workspaceId);
		}
		if (
			config.headers &&
			config.headers[SOURCE_INSTANCE_HEADER] == null &&
			(config.method ?? 'get').toLowerCase() !== 'get'
		) {
			config.headers[SOURCE_INSTANCE_HEADER] = SOURCE_INSTANCE_ID;
		}
		return config;
	},
	(error) => Promise.reject(error),
);

$axios.interceptors.response.use(
	(response) => response,
	async (error) => {
		if (isAbortError(error)) {
			throw error;
		}
		notifyFeatureDisabled(error);
		const config = error.config;

		// No config → nothing can be retried or replayed (request was
		// cancelled or failed before it was built).
		if (!config) {
			reportApiError('axios', error);
			throw error;
		}
		if (!config.retry) {
			config.retry = 0;
		}

		if (error.response?.status === 401) {
			return handleUnauthorizedResponse(error, {
				currentToken: () => store.state.token,
				readStored: readStoredToken,
				refresh: refreshAuthToken,
				replay: (retryConfig) => $axios(retryConfig as any),
				hardLogout: () => hardLogout(),
				withLock: withCrossTabLock,
			});
		}

		// Server errors are handled by the owning read operation or explicit UI retry.
		// Replaying mutations here can duplicate a write already accepted by the server.
		reportApiError('axios', error);

		throw error;
	},
);

export { hardLogout, refreshAuthToken };
export default $axios;
