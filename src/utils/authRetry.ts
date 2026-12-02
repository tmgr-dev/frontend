import {
	shouldReplayWithCurrentToken,
	wasSentWithCurrentToken,
} from '@/utils/sessionGuards';
import {
	isAuthUrl,
	type RefreshResult,
	type TokenEnvelope,
} from '@/utils/tokenRefresher';
import { parseStoredToken, TOKEN_STORAGE_KEY } from '@/utils/tokenSync';

export const MAX_AUTH_ADOPTIONS = 2;

export interface AuthRetryConfig {
	url?: string;
	headers?: { Authorization?: string; [key: string]: unknown };
	__authAdoptedCount?: number;
	__authRefreshedToken?: string;
}

export interface UnauthorizedErrorLike {
	config: AuthRetryConfig;
	response?: { status?: number };
}

export interface RejectedSession {
	rejectedToken?: string;
	rejectedRefreshToken?: string;
}

export interface AuthRetryDeps<TResponse> {
	currentToken: () => TokenEnvelope | null | undefined;
	readStored: () => TokenEnvelope | null;
	refresh: () => Promise<RefreshResult>;
	replay: (config: AuthRetryConfig) => Promise<TResponse>;
	hardLogout: () => Promise<void>;
	withLock?: <T>(fn: () => Promise<T>) => Promise<T>;
}

export interface StorageLike {
	getItem: (key: string) => string | null;
}

export interface LockManagerLike {
	request: <T>(name: string, callback: () => Promise<T>) => Promise<T>;
}

export const readStoredTokenSafe = (
	storage: StorageLike | null | undefined,
	fallback: TokenEnvelope | null | undefined,
): TokenEnvelope | null => {
	if (!storage) {
		return fallback ?? null;
	}
	try {
		const raw = storage.getItem(TOKEN_STORAGE_KEY);
		if (raw === null) {
			return null;
		}
		return parseStoredToken(raw);
	} catch {
		return fallback ?? null;
	}
};

export const withCrossTabLockFallback = async <T>(
	locks: LockManagerLike | null | undefined,
	name: string,
	fn: () => Promise<T>,
): Promise<T> => {
	if (!locks) {
		return fn();
	}
	let entered = false;
	try {
		return await locks.request(name, () => {
			entered = true;
			return fn();
		});
	} catch (error) {
		if (entered) {
			throw error;
		}
		return fn();
	}
};

export const sessionWasReplaced = (
	latestStored: TokenEnvelope | null,
	latestCurrent: TokenEnvelope | null | undefined,
	rejected?: RejectedSession,
): boolean => {
	const rejectedToken = rejected?.rejectedToken;
	const rejectedRefreshToken = rejected?.rejectedRefreshToken;
	if (latestStored?.token && latestStored.refresh_token) {
		if (
			rejectedRefreshToken &&
			latestStored.refresh_token !== rejectedRefreshToken
		) {
			return true;
		}
		if (
			!rejectedRefreshToken &&
			rejectedToken &&
			latestStored.token !== rejectedToken
		) {
			return true;
		}
	}
	if (
		latestCurrent?.token &&
		rejectedToken &&
		latestCurrent.token !== rejectedToken
	) {
		return true;
	}
	return false;
};

const noLock = <T>(fn: () => Promise<T>) => fn();

const logoutIfStillRejected = async <TResponse>(
	deps: AuthRetryDeps<TResponse>,
	rejected: RejectedSession,
): Promise<void> => {
	const withLock = deps.withLock ?? noLock;
	await withLock(async () => {
		if (sessionWasReplaced(deps.readStored(), deps.currentToken(), rejected)) {
			return;
		}
		await deps.hardLogout();
	});
};

export const handleUnauthorizedResponse = async <
	TError extends UnauthorizedErrorLike,
	TResponse,
>(
	error: TError,
	deps: AuthRetryDeps<TResponse>,
): Promise<TResponse> => {
	const config = error.config;
	if (isAuthUrl(config.url)) {
		throw error;
	}

	const currentAccess = deps.currentToken()?.token;
	if (!wasSentWithCurrentToken(config.headers?.Authorization, currentAccess)) {
		const adopted = config.__authAdoptedCount ?? 0;
		if (
			shouldReplayWithCurrentToken(
				config.headers?.Authorization,
				currentAccess,
				adopted >= MAX_AUTH_ADOPTIONS,
			)
		) {
			config.__authAdoptedCount = adopted + 1;
			return deps.replay(config);
		}
		throw error;
	}

	if (config.__authRefreshedToken) {
		if (config.__authRefreshedToken === currentAccess) {
			await logoutIfStillRejected(deps, {
				rejectedToken: config.__authRefreshedToken,
			});
		}
		throw error;
	}

	const result = await deps.refresh();
	if (result.status === 'refreshed') {
		config.__authRefreshedToken = result.token;
		return deps.replay(config);
	}
	if (result.status === 'adopted') {
		const adopted = config.__authAdoptedCount ?? 0;
		if (adopted < MAX_AUTH_ADOPTIONS) {
			config.__authAdoptedCount = adopted + 1;
			return deps.replay(config);
		}
		throw error;
	}
	if (result.status === 'transient') {
		throw error;
	}

	await logoutIfStillRejected(deps, {
		rejectedToken: result.rejectedToken,
		rejectedRefreshToken: result.rejectedRefreshToken,
	});
	throw error;
};
