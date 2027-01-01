import { FormSetting, Setting } from '@/actions/tmgr/settings';
import { currentLocale, isSupportedLocale, setLocale, t } from '@/i18n';
import $axios from '@/plugins/axios';
import store from '@/store';
import { pickThemeFromSettings } from '@/theme/reconcile';
import { formatApiError, isAbortError, reportApiError } from '@/utils/apiError';
import { isDesktopApp } from '@/utils/desktop';
import requestCache from '@/utils/requestCache';
import { createRequestSequence } from '@/utils/requestSequence';
import { browserTimeZone } from '@/utils/timezone';
import { detectUserTimeZone } from '@/utils/timezoneDetect';
import { parseStoredToken, TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import { withoutCurrentWorkspaceEntry } from '@/utils/workspaceContext';

import { ref, watch } from 'vue';

export { pickThemeFromSettings };

export const userLoading = ref(false);
export const userLoadError = ref<string | null>(null);

export interface User {
	has_avatar?: boolean;
	has_password?: boolean;
	has_placeholder_email?: boolean;
	id: number;
	email: string;
	role: number;
	name: string;
	email_verified?: boolean;
	email_verified_at?: string | null;
	desktop_app_seen_at?: string | null;
	settings: FormSetting[];
}

export interface BindEmailResult {
	pending_email: string;
	sent: boolean;
}

export interface ConfirmBindEmailResult {
	email: string;
	verified: boolean;
}

export const hasPlaceholderEmail = (
	user?: { has_placeholder_email?: boolean; email?: string | null } | null,
): boolean =>
	Boolean(
		user?.has_placeholder_email || user?.email?.endsWith('.placeholder.email'),
	);

export const bindUserEmail = async (
	email: string,
): Promise<BindEmailResult> => {
	const {
		data: { data },
	} = await $axios.post('user/email/bind', { email });

	return data;
};

export const confirmBindEmail = async (
	token: string,
): Promise<ConfirmBindEmailResult> => {
	const {
		data: { data },
	} = await $axios.post('auth/email/bind/confirm', { token });

	return data;
};

export const getUser = async () => {
	const sessionGeneration = store.state.sessionGeneration;
	userLoading.value = true;
	userLoadError.value = null;
	let data: User;
	try {
		// Coalesced but never cached: callers after a save expect fresh data, while the bootstrap fires
		// this from several places at once and used to send the same request two or three times.
		data = await requestCache.getOrFetch<User>(
			'user',
			async () => {
				const {
					data: { data: user },
				} = await $axios.get(
					'user',
					isDesktopApp()
						? { headers: { 'X-TMGR-Client': 'desktop' } }
						: undefined,
				);

				return user;
			},
			{ cache: false },
		);
	} catch (error) {
		if (
			store.state.sessionGeneration === sessionGeneration &&
			!isAbortError(error)
		) {
			userLoadError.value = formatApiError(
				error,
				t('common.errors.loadAccount'),
			);
			reportApiError('getUser', error);
		}
		throw error;
	} finally {
		if (store.state.sessionGeneration === sessionGeneration) {
			userLoading.value = false;
		}
	}

	if (store.state.sessionGeneration !== sessionGeneration) return data;

	store.commit('setUser', data);

	const picked = pickThemeFromSettings(data?.settings);
	if (picked.theme !== undefined) store.commit('setTheme', picked.theme);
	if (picked.colorScheme !== undefined)
		store.commit('setColorScheme', picked.colorScheme);

	void detectUserTimeZone({
		userId: data?.id,
		loggedIn: store.getters.isLoggedIn,
		saved: store.getters.userSettingByKey('timezone')?.value,
		detected: browserTimeZone(),
		save: (timezone) => saveUserTimeZone(timezone, true),
		onSaved: (timezone) => store.commit('setUserTimeZone', timezone),
	});

	void applyUserLanguage();

	return data;
};

const languageSettingKnown = () =>
	store.getters.isLoggedIn && !!store.getters.userSettingByKey('language');

export const saveUserLanguage = async (
	language: string,
	ifUnset = false,
): Promise<void> => {
	if (!languageSettingKnown()) return;
	await $axios.put(
		'user/language',
		ifUnset ? { language, if_unset: true } : { language },
	);
};

const applyUserLanguage = async () => {
	if (!languageSettingKnown()) return;
	const saved = store.getters.userSettingByKey('language')?.value;
	if (isSupportedLocale(saved)) {
		await setLocale(saved);
		return;
	}
	await saveUserLanguage(currentLocale(), true).catch(() => undefined);
};

export const saveUserTimeZone = async (
	timezone: string,
	ifUnset = false,
): Promise<string | undefined> => {
	const {
		data: { data },
	} = await $axios.put(
		'user/timezone',
		ifUnset ? { timezone, if_unset: true } : { timezone },
	);

	return data?.timezone;
};

const readRefreshToken = (): string | undefined => {
	try {
		const stored = parseStoredToken(localStorage.getItem(TOKEN_STORAGE_KEY));
		return (stored ?? store.state.token)?.refresh_token;
	} catch {
		return store.state.token?.refresh_token;
	}
};

export const updateUser = async (
	payload: User & {
		password?: string | null;
		password_confirmation?: string | null;
		current_password?: string | null;
	},
	options: { logoutOtherSessions?: boolean } = {},
) => {
	const {
		password,
		password_confirmation,
		current_password,
		logout_other_sessions: _logoutOtherSessions,
		current_refresh_token: _currentRefreshToken,
		...rest
	} = payload as typeof payload & Record<string, unknown>;
	const body: Record<string, unknown> = { ...rest };
	if (typeof password === 'string' && password !== '') {
		body.password = password;
		body.password_confirmation = password_confirmation;
		if (payload.has_password !== false) {
			body.current_password = current_password;
		}
		body.logout_other_sessions = options.logoutOtherSessions ?? true;
		const refreshToken = readRefreshToken();
		if (refreshToken) body.current_refresh_token = refreshToken;
	}

	const {
		data: { data },
	} = await $axios.put('user', body);

	return data;
};

export interface UserSettings {}

const settingsReads = createRequestSequence();

export const getUserSettings = async () => {
	const request = settingsReads.begin();
	const sessionGeneration = store.state.sessionGeneration;
	const {
		data: { data },
	} = await $axios.get('user/settings');

	if (
		store.state.sessionGeneration !== sessionGeneration ||
		!settingsReads.isCurrent(request)
	)
		return;

	if (data?.settings) {
		store.commit('setUserSettings', data.settings);
	}
};

export const updateUserSettings = async <T>(payload: T) => {
	const {
		data: { data },
	} = await $axios.put('user/settings', payload);

	return data;
};

export const patchUserSettings = async (settings: Record<string, any>) => {
	const controller = new AbortController();
	// A 401 can replay with refreshed credentials. Private preferences belong to the session that started the write.
	const stop = watch(
		() => store.state.sessionGeneration,
		() => controller.abort(),
		{ flush: 'sync' },
	);
	const write = async () => {
		const {
			data: { data },
		} = await $axios.patch('user/settings', settings, {
			signal: controller.signal,
		});
		if (!controller.signal.aborted) settingsReads.begin();
		return data;
	};
	try {
		return typeof navigator !== 'undefined' && navigator.locks
			? await navigator.locks.request(
					'tmgr-user-preferences',
					{ signal: controller.signal },
					write,
				)
			: await write();
	} finally {
		stop();
	}
};

export const getUserSettingsV2 = async (): Promise<Setting[]> => {
	const {
		data: { data },
	} = await $axios.get('v2/user/settings');

	return data;
};

export interface UpdateUserSettingsOptions {
	setDefaultWorkspace?: boolean;
}

export const updateUserSettingsV2 = async (
	payload: UserSettings,
	options?: UpdateUserSettingsOptions,
) => {
	const rewritten = withoutCurrentWorkspaceEntry(
		payload,
		store.getters.userSettingByKey('current_workspace')?.id,
		options?.setDefaultWorkspace,
	);
	const {
		data: { data },
	} = await $axios.put('v2/user/settings', rewritten);

	return data;
};

export const persistThemeSettings = async (
	theme: string,
	colorScheme: string,
) => {
	const current = Array.isArray(store.state.user?.settings)
		? store.state.user.settings
		: [];
	const payload = current
		.filter((s: any) => typeof s.id === 'number')
		.flatMap((s: any) => {
			if (s.key === 'theme') return [{ id: s.id, value: theme }];
			if (s.key === 'colorScheme') return [{ id: s.id, value: colorScheme }];
			return [];
		});
	const updatedUser = await updateUserSettingsV2(payload);
	store.commit('setUser', updatedUser);
};
