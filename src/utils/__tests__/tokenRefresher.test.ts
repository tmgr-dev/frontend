import { createTokenRefresher, isAuthUrl } from '../tokenRefresher';

describe('isAuthUrl', () => {
	it.each([
		'auth/login',
		'/auth/login',
		'auth/login/github/redirect',
		'auth/register',
		'auth/refresh',
	])('returns true for %s', (url) => expect(isAuthUrl(url)).toBe(true));

	it.each(['auth/logout', 'tasks/1', 'workspaces', undefined])(
		'returns false for %s',
		(url) => expect(isAuthUrl(url as string | undefined)).toBe(false),
	);
});

const stored = (token: string, refresh: string) => () => ({
	token,
	refresh_token: refresh,
});

const httpError = (status: number) =>
	Object.assign(new Error(`HTTP ${status}`), { response: { status } });

describe('createTokenRefresher', () => {
	it('returns unauthorized without calling post when storage holds no refresh token', async () => {
		const post = jest.fn();
		const refresh = createTokenRefresher({
			readStored: () => null,
			currentAccessToken: () => 'a',
			post,
			onSuccess: jest.fn(),
		});
		await expect(refresh()).resolves.toEqual({
			status: 'unauthorized',
			rejectedToken: 'a',
		});
		expect(post).not.toHaveBeenCalled();
	});

	it('posts the refresh token from storage, not the one this tab remembers', async () => {
		const post = jest
			.fn()
			.mockResolvedValue({ token: 'new-access', refresh_token: 'new-refresh' });
		const refresh = createTokenRefresher({
			readStored: stored('a', 'stored-refresh'),
			currentAccessToken: () => 'a',
			post,
			onSuccess: jest.fn(),
		});
		await expect(refresh()).resolves.toEqual({
			status: 'refreshed',
			token: 'new-access',
		});
		expect(post).toHaveBeenCalledWith('stored-refresh');
	});

	it('resolves refreshed access token and commits envelope on success', async () => {
		const envelope = { token: 'new-access', refresh_token: 'new-refresh' };
		const onSuccess = jest.fn();
		const refresh = createTokenRefresher({
			readStored: stored('a', 'old-refresh'),
			currentAccessToken: () => 'a',
			post: jest.fn().mockResolvedValue(envelope),
			onSuccess,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'refreshed',
			token: 'new-access',
		});
		expect(onSuccess).toHaveBeenCalledWith(envelope);
	});

	it('adopts a token another tab already rotated instead of posting', async () => {
		const post = jest.fn();
		const onSuccess = jest.fn();
		const refresh = createTokenRefresher({
			readStored: stored('b', 'r2'),
			currentAccessToken: () => 'a',
			post,
			onSuccess,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'adopted',
			token: 'b',
		});
		expect(post).not.toHaveBeenCalled();
		expect(onSuccess).toHaveBeenCalledWith({ token: 'b', refresh_token: 'r2' });
	});

	it('runs the refresh inside the provided cross-tab lock', async () => {
		let lockAcquired = 0;
		const withLock = <T>(fn: () => Promise<T>) => {
			lockAcquired += 1;
			return fn();
		};
		const refresh = createTokenRefresher({
			readStored: stored('a', 'r'),
			currentAccessToken: () => 'a',
			post: jest.fn().mockResolvedValue({ token: 't', refresh_token: 'r2' }),
			onSuccess: jest.fn(),
			withLock,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'refreshed',
			token: 't',
		});
		expect(lockAcquired).toBe(1);
	});

	it('re-reads storage after acquiring the lock', async () => {
		let snapshot = { token: 'a', refresh_token: 'r1' };
		const withLock = <T>(fn: () => Promise<T>) => {
			snapshot = { token: 'b', refresh_token: 'r2' };
			return fn();
		};
		const post = jest.fn();
		const refresh = createTokenRefresher({
			readStored: () => snapshot,
			currentAccessToken: () => 'a',
			post,
			onSuccess: jest.fn(),
			withLock,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'adopted',
			token: 'b',
		});
		expect(post).not.toHaveBeenCalled();
	});

	it.each([
		['undefined', undefined],
		['missing token', { refresh_token: 'r2' }],
		['missing refresh_token', { token: 'new-access' }],
		['empty refresh_token', { token: 'new-access', refresh_token: '' }],
		['non-string token', { token: 123, refresh_token: 'r2' }],
		['non-string refresh_token', { token: 'new-access', refresh_token: {} }],
	])(
		'treats malformed refresh envelope (%s) as transient without committing',
		async (_label, envelope) => {
			const onSuccess = jest.fn();
			const refresh = createTokenRefresher({
				readStored: stored('a', 'old-refresh'),
				currentAccessToken: () => 'a',
				post: jest.fn().mockResolvedValue(envelope as never),
				onSuccess,
			});
			await expect(refresh()).resolves.toEqual({ status: 'transient' });
			expect(onSuccess).not.toHaveBeenCalled();
		},
	);

	it('discards a stale refresh response when storage was cleared (logout) while post was pending', async () => {
		let snapshot: { token: string; refresh_token: string } | null = {
			token: 'a',
			refresh_token: 'r1',
		};
		const onSuccess = jest.fn();
		const refresh = createTokenRefresher({
			readStored: () => snapshot,
			currentAccessToken: () => 'a',
			post: jest.fn().mockImplementation(async () => {
				snapshot = null;
				return { token: 'stale-new', refresh_token: 'r-stale-new' };
			}),
			onSuccess,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'unauthorized',
			rejectedToken: 'a',
			rejectedRefreshToken: 'r1',
		});
		expect(onSuccess).not.toHaveBeenCalled();
	});

	it('adopts a newer session instead of overwriting it when another login/rotation landed while post was pending', async () => {
		let snapshot = { token: 'a', refresh_token: 'r1' };
		const onSuccess = jest.fn();
		const refresh = createTokenRefresher({
			readStored: () => snapshot,
			currentAccessToken: () => 'a',
			post: jest.fn().mockImplementation(async () => {
				snapshot = { token: 'fresh-login', refresh_token: 'r-fresh-login' };
				return { token: 'stale-new', refresh_token: 'r-stale-new' };
			}),
			onSuccess,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'adopted',
			token: 'fresh-login',
		});
		expect(onSuccess).toHaveBeenCalledWith({
			token: 'fresh-login',
			refresh_token: 'r-fresh-login',
		});
	});

	it.each([401, 403])(
		'returns unauthorized on terminal HTTP %d when storage still holds the rejected refresh token',
		async (status) => {
			const refresh = createTokenRefresher({
				readStored: stored('a', 'old-refresh'),
				currentAccessToken: () => 'a',
				post: jest.fn().mockRejectedValue(httpError(status)),
				onSuccess: jest.fn(),
			});
			await expect(refresh()).resolves.toEqual({
				status: 'unauthorized',
				rejectedToken: 'a',
				rejectedRefreshToken: 'old-refresh',
			});
		},
	);

	it('adopts a newer session from storage when a terminal 401 loses a race with a fresh login or rotation', async () => {
		let snapshot = { token: 'a', refresh_token: 'r1' };
		const onSuccess = jest.fn();
		const refresh = createTokenRefresher({
			readStored: () => snapshot,
			currentAccessToken: () => 'a',
			post: jest.fn().mockImplementation(async () => {
				snapshot = { token: 'b', refresh_token: 'r2' };
				throw httpError(401);
			}),
			onSuccess,
		});
		await expect(refresh()).resolves.toEqual({
			status: 'adopted',
			token: 'b',
		});
		expect(onSuccess).toHaveBeenCalledWith({ token: 'b', refresh_token: 'r2' });
	});

	it.each([
		['network offline', new Error('Network Error')],
		['timeout', Object.assign(new Error('timeout'), { code: 'ECONNABORTED' })],
		['HTTP 429', httpError(429)],
		['HTTP 500', httpError(500)],
		['HTTP 502', httpError(502)],
		['HTTP 503', httpError(503)],
		['HTTP 504', httpError(504)],
	])(
		'returns transient on %s so valid refresh tokens are preserved',
		async (_label, error) => {
			const onSuccess = jest.fn();
			const refresh = createTokenRefresher({
				readStored: stored('a', 'old-refresh'),
				currentAccessToken: () => 'a',
				post: jest.fn().mockRejectedValue(error),
				onSuccess,
			});
			await expect(refresh()).resolves.toEqual({ status: 'transient' });
			expect(onSuccess).not.toHaveBeenCalled();
		},
	);

	it('returns transient when the lock itself rejects', async () => {
		const refresh = createTokenRefresher({
			readStored: stored('a', 'r'),
			currentAccessToken: () => 'a',
			post: jest.fn(),
			onSuccess: jest.fn(),
			withLock: () => Promise.reject(new Error('lock unavailable')),
		});
		await expect(refresh()).resolves.toEqual({ status: 'transient' });
	});

	it('single-flight: concurrent calls share one post', async () => {
		let resolvePost!: (v: { token: string; refresh_token: string }) => void;
		const post = jest
			.fn()
			.mockReturnValue(new Promise((r) => (resolvePost = r)));
		const refresh = createTokenRefresher({
			readStored: stored('a', 'old-refresh'),
			currentAccessToken: () => 'a',
			post,
			onSuccess: jest.fn(),
		});
		const p1 = refresh();
		const p2 = refresh();
		resolvePost({ token: 'fresh', refresh_token: 'r-fresh' });
		await expect(Promise.all([p1, p2])).resolves.toEqual([
			{ status: 'refreshed', token: 'fresh' },
			{ status: 'refreshed', token: 'fresh' },
		]);
		expect(post).toHaveBeenCalledTimes(1);
	});

	it('allows a new refresh after the previous one settles', async () => {
		const post = jest
			.fn()
			.mockResolvedValue({ token: 't', refresh_token: 'r2' });
		const refresh = createTokenRefresher({
			readStored: stored('a', 'r'),
			currentAccessToken: () => 'a',
			post,
			onSuccess: jest.fn(),
		});
		await refresh();
		await refresh();
		expect(post).toHaveBeenCalledTimes(2);
	});
});
