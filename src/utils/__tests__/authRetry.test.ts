import {
	handleUnauthorizedResponse,
	readStoredTokenSafe,
	withCrossTabLockFallback,
	type AuthRetryConfig,
	type LockManagerLike,
} from '../authRetry';
import type { RefreshResult, TokenEnvelope } from '../tokenRefresher';

const unauthorizedError = (config: AuthRetryConfig) => ({
	config,
	response: { status: 401 },
});

describe('handleUnauthorizedResponse', () => {
	it('never refreshes or logs out on auth URLs', async () => {
		const refresh = jest.fn();
		const hardLogout = jest.fn();
		const replay = jest.fn();
		const err = unauthorizedError({
			url: 'auth/login',
			headers: { Authorization: 'Bearer a' },
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 'a', refresh_token: 'r1' }),
				readStored: () => ({ token: 'a', refresh_token: 'r1' }),
				refresh,
				replay,
				hardLogout,
			}),
		).rejects.toBe(err);

		expect(refresh).not.toHaveBeenCalled();
		expect(hardLogout).not.toHaveBeenCalled();
		expect(replay).not.toHaveBeenCalled();
	});

	it('preserves session (no hardLogout) when refresh hits a transient failure', async () => {
		const hardLogout = jest.fn();
		const replay = jest.fn();
		const err = unauthorizedError({
			url: 'tasks',
			headers: { Authorization: 'Bearer expired' },
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 'expired', refresh_token: 'valid-r' }),
				readStored: () => ({ token: 'expired', refresh_token: 'valid-r' }),
				refresh: async () => ({ status: 'transient' }),
				replay,
				hardLogout,
			}),
		).rejects.toBe(err);

		expect(hardLogout).not.toHaveBeenCalled();
		expect(replay).not.toHaveBeenCalled();
	});

	it('still calls server refresh if an adopted token from another tab also returns 401', async () => {
		let storeToken: TokenEnvelope = { token: 't1', refresh_token: 'r1' };
		let storageToken: TokenEnvelope = {
			token: 't2-expired',
			refresh_token: 'r2',
		};
		const hardLogout = jest.fn();
		const config: AuthRetryConfig = {
			url: 'tasks',
			headers: { Authorization: 'Bearer t1' },
		};

		const refresh = jest
			.fn<Promise<RefreshResult>, []>()
			.mockImplementationOnce(async () => {
				storeToken = storageToken;
				return { status: 'adopted', token: 't2-expired' };
			})
			.mockImplementationOnce(async () => {
				storeToken = { token: 't3-fresh', refresh_token: 'r3' };
				storageToken = storeToken;
				return { status: 'refreshed', token: 't3-fresh' };
			});

		const replay: jest.Mock<
			Promise<{ status: number; data: string }>,
			[AuthRetryConfig]
		> = jest.fn(
			async (
				cfg: AuthRetryConfig,
			): Promise<{ status: number; data: string }> => {
				cfg.headers = { Authorization: `Bearer ${storeToken.token}` };
				if (storeToken.token === 't2-expired') {
					return handleUnauthorizedResponse(unauthorizedError(cfg), {
						currentToken: () => storeToken,
						readStored: () => storageToken,
						refresh,
						replay,
						hardLogout,
					});
				}
				return { status: 200, data: 'ok' };
			},
		);

		const result = await handleUnauthorizedResponse(unauthorizedError(config), {
			currentToken: () => storeToken,
			readStored: () => storageToken,
			refresh,
			replay,
			hardLogout,
		});

		expect(result).toEqual({ status: 200, data: 'ok' });
		expect(refresh).toHaveBeenCalledTimes(2);
		expect(replay).toHaveBeenCalledTimes(2);
		expect(hardLogout).not.toHaveBeenCalled();
	});

	it('stops replaying without hardLogout when adoption limit is exhausted', async () => {
		const hardLogout = jest.fn();
		const replay = jest.fn();
		const err = unauthorizedError({
			url: 'tasks',
			headers: { Authorization: 'Bearer t1' },
			__authAdoptedCount: 2,
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 't1', refresh_token: 'r1' }),
				readStored: () => ({ token: 't2', refresh_token: 'r2' }),
				refresh: async () => ({ status: 'adopted', token: 't2' }),
				replay,
				hardLogout,
			}),
		).rejects.toBe(err);

		expect(replay).not.toHaveBeenCalled();
		expect(hardLogout).not.toHaveBeenCalled();
	});

	it('calls hardLogout on terminal unauthorized when storage still matches the rejected token', async () => {
		const hardLogout = jest.fn().mockResolvedValue(undefined);
		const err = unauthorizedError({
			url: 'tasks',
			headers: { Authorization: 'Bearer t1' },
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 't1', refresh_token: 'r1' }),
				readStored: () => ({ token: 't1', refresh_token: 'r1' }),
				refresh: async () => ({
					status: 'unauthorized',
					rejectedToken: 't1',
					rejectedRefreshToken: 'r1',
				}),
				replay: jest.fn(),
				hardLogout,
			}),
		).rejects.toBe(err);

		expect(hardLogout).toHaveBeenCalledTimes(1);
	});

	it('skips hardLogout on TOCTOU race when a newer session lands while waiting for the logout lock', async () => {
		const hardLogout = jest.fn().mockResolvedValue(undefined);
		let storageToken: TokenEnvelope = { token: 't1', refresh_token: 'r1' };
		const err = unauthorizedError({
			url: 'tasks',
			headers: { Authorization: 'Bearer t1' },
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 't1', refresh_token: 'r1' }),
				readStored: () => storageToken,
				refresh: async () => ({
					status: 'unauthorized',
					rejectedToken: 't1',
					rejectedRefreshToken: 'r1',
				}),
				replay: jest.fn(),
				hardLogout,
				withLock: async (fn) => {
					storageToken = { token: 't-new-login', refresh_token: 'r-new-login' };
					return fn();
				},
			}),
		).rejects.toBe(err);

		expect(hardLogout).not.toHaveBeenCalled();
	});

	it('calls hardLogout when a freshly server-minted token is immediately rejected with 401', async () => {
		const hardLogout = jest.fn().mockResolvedValue(undefined);
		const err = unauthorizedError({
			url: 'tasks',
			headers: { Authorization: 'Bearer t-fresh' },
			__authRefreshedToken: 't-fresh',
		});

		await expect(
			handleUnauthorizedResponse(err, {
				currentToken: () => ({ token: 't-fresh', refresh_token: 'r-fresh' }),
				readStored: () => ({ token: 't-fresh', refresh_token: 'r-fresh' }),
				refresh: jest.fn(),
				replay: jest.fn(),
				hardLogout,
			}),
		).rejects.toBe(err);

		expect(hardLogout).toHaveBeenCalledTimes(1);
	});
});

describe('readStoredTokenSafe', () => {
	it('returns null when storage key is absent without resurrecting fallback token', () => {
		const storage = { getItem: jest.fn().mockReturnValue(null) };
		expect(
			readStoredTokenSafe(storage, {
				token: 'stale',
				refresh_token: 'r-stale',
			}),
		).toBeNull();
	});

	it('falls back to in-memory token only when storage throws', () => {
		const storage = {
			getItem: jest.fn(() => {
				throw new Error('SecurityError');
			}),
		};
		const fallback = { token: 'mem', refresh_token: 'r-mem' };
		expect(readStoredTokenSafe(storage, fallback)).toBe(fallback);
	});
});

describe('withCrossTabLockFallback', () => {
	it('falls back to running fn when lock acquisition rejects before entering callback', async () => {
		const fn = jest.fn().mockResolvedValue('ok');
		const locks = {
			request: jest.fn().mockRejectedValue(new Error('Lock denied')),
		};
		await expect(
			withCrossTabLockFallback(locks, 'tmgr-token-refresh', fn),
		).resolves.toBe('ok');
		expect(fn).toHaveBeenCalledTimes(1);
	});

	it('does not rerun fn if fn itself throws after lock was acquired', async () => {
		const boom = new Error('callback failed');
		const fn = jest.fn().mockRejectedValue(boom);
		const locks: LockManagerLike = {
			request: <T>(_name: string, cb: () => Promise<T>): Promise<T> => cb(),
		};
		await expect(
			withCrossTabLockFallback(locks, 'tmgr-token-refresh', fn),
		).rejects.toBe(boom);
		expect(fn).toHaveBeenCalledTimes(1);
	});
});
