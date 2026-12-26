import { isDesktopApp } from '@/utils/desktop';
import {
	parseStoredToken,
	TOKEN_STORAGE_KEY,
	tokenSubject,
} from '@/utils/tokenSync';
import { invoke } from '@tauri-apps/api/core';

const readToken = () => {
	try {
		return parseStoredToken(localStorage.getItem(TOKEN_STORAGE_KEY));
	} catch {
		return null;
	}
};

let queue: Promise<void> = Promise.resolve();

const enqueue = (job: () => Promise<void>): Promise<void> => {
	queue = queue.then(job, job);
	return queue;
};

const resolveApiBase = (apiBase: string | undefined) => {
	if (!apiBase) return null;
	try {
		const { protocol } = new URL(apiBase);
		return protocol === 'https:' || protocol === 'http:' ? apiBase : null;
	} catch {
		return null;
	}
};

/** Hands the cloud session to the chat relay in Rust; a no-op without a cloud token. */
export const syncRelayAuth = (
	apiBase: string | undefined,
	userId?: number,
): Promise<void> =>
	enqueue(async () => {
		const base = resolveApiBase(apiBase);
		if (!isDesktopApp() || !base) return;
		const envelope = readToken();
		if (!envelope?.token) return;
		const id = userId ?? tokenSubject(envelope);
		if (!id) return;
		try {
			await invoke('manager_set_relay_auth', {
				token: envelope.token,
				userId: id,
				apiBase: base,
			});
		} catch {
			// Older shells lack the command; the error text could carry the token.
		}
	});

export const clearRelayAuth = (): Promise<void> =>
	enqueue(async () => {
		if (!isDesktopApp()) return;
		try {
			await invoke('manager_clear_relay_auth');
		} catch {
			// Older shells lack the command.
		}
	});

type Mutation = { type: string; payload?: unknown };
type RelayStore = {
	state: { token?: { token?: string } | null; user?: { id?: unknown } | null };
	subscribe: (fn: (mutation: Mutation) => void) => unknown;
};

const userIdOf = (user: { id?: unknown } | null | undefined) => {
	const id = Number(user?.id);
	return Number.isSafeInteger(id) && id > 0 ? id : undefined;
};

export const VOICE_CALL_AUTH_REFRESH_EVENT =
	'manager://voice-call-auth-refresh';

/** Main window only: mirrors login, token refresh, logout and account switch into Rust. */
export const installRelayAuthSync = (
	store: RelayStore,
	apiBase: string | undefined,
	refreshToken?: () => Promise<unknown>,
) => {
	let last: string | null = null;
	const push = () => {
		const token = store.state.token?.token;
		const userId = userIdOf(store.state.user);
		if (!token || !userId) {
			if (last === null) return;
			last = null;
			return void clearRelayAuth();
		}
		const key = `${userId}:${token}`;
		if (key === last) return;
		last = key;
		void syncRelayAuth(apiBase, userId);
	};
	push();
	store.subscribe((mutation) => {
		if (mutation.type === 'setToken' || mutation.type === 'setUser') push();
	});

	if (refreshToken && isDesktopApp()) {
		let refreshing: Promise<void> | null = null;
		const handleRefreshRequest = (syncOnly: boolean) => {
			if (syncOnly) {
				return syncRelayAuth(apiBase, userIdOf(store.state.user)).then(() => {
					const stored = readToken();
					const userId =
						userIdOf(store.state.user) ?? tokenSubject(stored) ?? undefined;
					if (stored?.token && userId) {
						last = `${userId}:${stored.token}`;
					}
				});
			}
			if (refreshing) return refreshing;
			refreshing = (async () => {
				try {
					await refreshToken();
				} catch {
					// Still sync any valid token currently in store.
				}
				const token = store.state.token?.token;
				const userId = userIdOf(store.state.user);
				if (token && userId) {
					last = `${userId}:${token}`;
					await syncRelayAuth(apiBase, userId);
				}
			})().finally(() => {
				refreshing = null;
			});
			return refreshing;
		};

		void import('@tauri-apps/api/event')
			.then(({ listen }) =>
				listen<{ syncOnly?: boolean } | null>(
					VOICE_CALL_AUTH_REFRESH_EVENT,
					(event) => {
						void handleRefreshRequest(Boolean(event.payload?.syncOnly));
					},
				),
			)
			.catch(() => undefined);
	}
};
