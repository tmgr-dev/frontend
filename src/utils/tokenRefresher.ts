export interface TokenEnvelope {
	token: string;
	refresh_token?: string;
	[key: string]: unknown;
}

export type RefreshResult =
	| { status: 'refreshed'; token: string }
	| { status: 'adopted'; token: string }
	| {
			status: 'unauthorized';
			rejectedToken?: string;
			rejectedRefreshToken?: string;
	  }
	| { status: 'transient' };

export interface TokenRefresherDeps {
	readStored: () => TokenEnvelope | null;
	currentAccessToken: () => string | undefined;
	post: (refreshToken: string) => Promise<TokenEnvelope>;
	onSuccess: (envelope: TokenEnvelope) => void;
	withLock?: <T>(fn: () => Promise<T>) => Promise<T>;
}

const AUTH_URL_PATTERN = /^\/?auth\/(login|register|refresh)(\/|$)/;

export const isAuthUrl = (url: string | undefined): boolean =>
	!!url && AUTH_URL_PATTERN.test(url);

export const isTerminalAuthError = (error: unknown): boolean => {
	const status = (error as { response?: { status?: number } })?.response
		?.status;
	return status === 401 || status === 403;
};

const isNonEmptyString = (value: unknown): value is string =>
	typeof value === 'string' && value.length > 0;

const isCompleteEnvelope = (
	envelope: unknown,
): envelope is TokenEnvelope & { token: string; refresh_token: string } =>
	!!envelope &&
	typeof envelope === 'object' &&
	isNonEmptyString((envelope as TokenEnvelope).token) &&
	isNonEmptyString((envelope as TokenEnvelope).refresh_token);

const noLock = <T>(fn: () => Promise<T>) => fn();

// Re-reads storage under a cross-tab lock so a tab adopts another tab's
// rotation instead of replaying a retired refresh token. Non-auth failures
// resolve as 'transient' so transient network/5xx/429 glitches never wipe a
// valid refresh token.
export const createTokenRefresher = (deps: TokenRefresherDeps) => {
	let inFlight: Promise<RefreshResult> | null = null;
	const withLock = deps.withLock ?? noLock;

	const refreshOnce = async (): Promise<RefreshResult> => {
		const stored = deps.readStored();
		if (!isNonEmptyString(stored?.refresh_token)) {
			return {
				status: 'unauthorized',
				rejectedToken: isNonEmptyString(stored?.token)
					? stored.token
					: deps.currentAccessToken(),
			};
		}
		if (
			isNonEmptyString(stored.token) &&
			stored.token !== deps.currentAccessToken()
		) {
			deps.onSuccess(stored);
			return { status: 'adopted', token: stored.token };
		}
		const usedRefreshToken = stored.refresh_token;
		try {
			const envelope = await deps.post(usedRefreshToken);
			if (!isCompleteEnvelope(envelope)) {
				return { status: 'transient' };
			}
			const latest = deps.readStored();
			if (!latest) {
				return {
					status: 'unauthorized',
					rejectedToken: stored.token,
					rejectedRefreshToken: usedRefreshToken,
				};
			}
			if (latest.refresh_token !== usedRefreshToken) {
				if (isCompleteEnvelope(latest)) {
					deps.onSuccess(latest);
					return { status: 'adopted', token: latest.token };
				}
				return { status: 'transient' };
			}
			deps.onSuccess(envelope);
			return { status: 'refreshed', token: envelope.token };
		} catch (error) {
			if (!isTerminalAuthError(error)) {
				return { status: 'transient' };
			}
			const latest = deps.readStored();
			if (
				isCompleteEnvelope(latest) &&
				latest.refresh_token !== usedRefreshToken
			) {
				deps.onSuccess(latest);
				return { status: 'adopted', token: latest.token };
			}
			return {
				status: 'unauthorized',
				rejectedToken: stored.token,
				rejectedRefreshToken: usedRefreshToken,
			};
		}
	};

	return (): Promise<RefreshResult> => {
		if (inFlight) {
			return inFlight;
		}
		inFlight = withLock(refreshOnce)
			.catch((): RefreshResult => ({ status: 'transient' }))
			.finally(() => {
				inFlight = null;
			});
		return inFlight;
	};
};
