const mockInvoke = jest.fn();
const mockListen = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@tauri-apps/api/event', () => ({
	listen: (...args: unknown[]) => mockListen(...args),
}));

import { TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import {
	createTauriVoiceTransport,
	isTokenNearExpiry,
} from '../voice/voiceCallClient';

function makeJwt(expSeconds: number): string {
	const header = Buffer.from(JSON.stringify({ alg: 'HS256' })).toString(
		'base64url',
	);
	const payload = Buffer.from(
		JSON.stringify({ sub: 42, exp: expSeconds }),
	).toString('base64url');
	return `${header}.${payload}.sig`;
}

describe('createTauriVoiceTransport token refresh on HTTP 401', () => {
	let unlistenMsg: jest.Mock;
	let unlistenClose: jest.Mock;
	const originalFetch = global.fetch;
	const originalLocalStorage = globalThis.localStorage;
	let storageData: Map<string, string>;

	beforeEach(() => {
		jest.clearAllMocks();
		storageData = new Map<string, string>();
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: (key: string) => storageData.get(key) ?? null,
				setItem: (key: string, val: string) => {
					storageData.set(key, val);
				},
				removeItem: (key: string) => {
					storageData.delete(key);
				},
				clear: () => {
					storageData.clear();
				},
			},
		});
		unlistenMsg = jest.fn();
		unlistenClose = jest.fn();
		mockListen
			.mockResolvedValueOnce(unlistenMsg)
			.mockResolvedValueOnce(unlistenClose);
	});

	afterEach(() => {
		global.fetch = originalFetch;
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: originalLocalStorage,
		});
	});

	it('catches HTTP 401, refreshes once via /api/auth/refresh, retries with fresh token, and succeeds', async () => {
		const validLookingJwt = makeJwt(Math.floor(Date.now() / 1000) + 3600);
		const refreshedJwt = makeJwt(Math.floor(Date.now() / 1000) + 7200);
		localStorage.setItem(
			TOKEN_STORAGE_KEY,
			JSON.stringify({
				token: validLookingJwt,
				refresh_token: 'refresh-old',
			}),
		);

		const mockFetch = jest.fn().mockResolvedValue({
			ok: true,
			json: async () => ({
				data: {
					token: refreshedJwt,
					refresh_token: 'refresh-new',
				},
			}),
		});
		global.fetch = mockFetch as unknown as typeof fetch;

		mockInvoke
			.mockRejectedValueOnce('voice call handshake rejected (HTTP 401)')
			.mockResolvedValueOnce('vc_conn_2');

		const transport = createTauriVoiceTransport({
			apiBase: 'https://api.tmgr.dev',
		});

		await transport.connect({
			onMessage: jest.fn(),
			onClose: jest.fn(),
		});

		expect(mockFetch).toHaveBeenCalledTimes(1);
		expect(mockFetch).toHaveBeenCalledWith(
			'https://api.tmgr.dev/api/auth/refresh',
			expect.objectContaining({
				method: 'POST',
				body: JSON.stringify({ refresh_token: 'refresh-old' }),
			}),
		);
		expect(mockInvoke).toHaveBeenCalledTimes(2);
		expect(mockInvoke).toHaveBeenNthCalledWith(
			1,
			'manager_voice_call_connect',
			{ apiBase: 'https://api.tmgr.dev', token: validLookingJwt },
		);
		expect(mockInvoke).toHaveBeenNthCalledWith(
			2,
			'manager_voice_call_connect',
			{ apiBase: 'https://api.tmgr.dev', token: refreshedJwt },
		);
		expect(JSON.parse(localStorage.getItem(TOKEN_STORAGE_KEY)!)).toEqual({
			token: refreshedJwt,
			refresh_token: 'refresh-new',
		});
		expect(unlistenMsg).not.toHaveBeenCalled();
		expect(unlistenClose).not.toHaveBeenCalled();
	});

	it('does not loop on a second HTTP 401, cleans up listeners, and surfaces the error', async () => {
		const refreshToken = jest.fn().mockResolvedValue('fresh-tok');
		mockInvoke
			.mockRejectedValueOnce('voice call handshake rejected (HTTP 401)')
			.mockRejectedValueOnce('voice call handshake rejected (HTTP 401)');

		const transport = createTauriVoiceTransport({
			apiBase: 'https://api.tmgr.dev',
			getToken: () => 'stale-tok',
			refreshToken,
		});

		await expect(
			transport.connect({
				onMessage: jest.fn(),
				onClose: jest.fn(),
			}),
		).rejects.toBe('voice call handshake rejected (HTTP 401)');

		expect(refreshToken).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledTimes(2);
		expect(unlistenMsg).toHaveBeenCalledTimes(1);
		expect(unlistenClose).toHaveBeenCalledTimes(1);
	});

	it('proactively refreshes an expired JWT before connecting and never refreshes twice', async () => {
		const expiredJwt = makeJwt(Math.floor(Date.now() / 1000) - 30);
		const freshJwt = makeJwt(Math.floor(Date.now() / 1000) + 3600);
		const refreshToken = jest.fn().mockResolvedValue(freshJwt);

		mockInvoke.mockResolvedValueOnce('vc_conn_1');

		const transport = createTauriVoiceTransport({
			apiBase: 'https://api.tmgr.dev/api/',
			getToken: () => expiredJwt,
			refreshToken,
		});

		await transport.connect({
			onMessage: jest.fn(),
			onClose: jest.fn(),
		});

		expect(refreshToken).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_connect', {
			apiBase: 'https://api.tmgr.dev/api/',
			token: freshJwt,
		});
	});

	it('does not refresh on non-401 errors and cleans up listeners', async () => {
		const refreshToken = jest.fn();
		mockInvoke.mockRejectedValueOnce('voice call connection timed out');

		const transport = createTauriVoiceTransport({
			apiBase: 'https://api.tmgr.dev',
			getToken: () => 'opaque-tok',
			refreshToken,
		});

		await expect(
			transport.connect({
				onMessage: jest.fn(),
				onClose: jest.fn(),
			}),
		).rejects.toBe('voice call connection timed out');

		expect(refreshToken).not.toHaveBeenCalled();
		expect(unlistenMsg).toHaveBeenCalledTimes(1);
		expect(unlistenClose).toHaveBeenCalledTimes(1);
	});

	it('detects JWT expiry with skew and ignores non-JWT strings', () => {
		const now = 1_700_000_000_000;
		const nowSec = Math.floor(now / 1000);
		expect(isTokenNearExpiry(makeJwt(nowSec - 10), now)).toBe(true);
		expect(isTokenNearExpiry(makeJwt(nowSec + 30), now)).toBe(true);
		expect(isTokenNearExpiry(makeJwt(nowSec + 300), now)).toBe(false);
		expect(isTokenNearExpiry('not-a-jwt', now)).toBe(false);
	});

	it('falls back to desktop bridge token refresh when localStorage has no token or refresh_token', async () => {
		const g = globalThis as unknown as { window?: unknown };
		const originalWindow = g.window;
		g.window = { __TAURI_INTERNALS__: {} };
		try {
			const freshJwt = makeJwt(Math.floor(Date.now() / 1000) + 3600);
			mockInvoke.mockImplementation(
				async (cmd: string, args?: Record<string, unknown>) => {
					if (cmd === 'manager_voice_call_auth_token') {
						return args?.forceRefresh ? freshJwt : null;
					}
					if (cmd === 'manager_voice_call_connect') {
						return 'vc_conn_bridge';
					}
					return null;
				},
			);

			const transport = createTauriVoiceTransport({
				apiBase: 'https://api.tmgr.dev',
			});

			await transport.connect({
				onMessage: jest.fn(),
				onClose: jest.fn(),
			});

			expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_auth_token', {
				forceRefresh: false,
			});
			expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_auth_token', {
				forceRefresh: true,
			});
			expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_connect', {
				apiBase: 'https://api.tmgr.dev',
				token: freshJwt,
			});
		} finally {
			if (originalWindow === undefined) {
				delete g.window;
			} else {
				g.window = originalWindow;
			}
		}
	});

	it('syncs a locally refreshed token to desktop state.switch via main bridge', async () => {
		const g = globalThis as unknown as { window?: unknown };
		const originalWindow = g.window;
		g.window = { __TAURI_INTERNALS__: {} };
		try {
			const expiredJwt = makeJwt(Math.floor(Date.now() / 1000) - 60);
			const refreshedJwt = makeJwt(Math.floor(Date.now() / 1000) + 3600);
			localStorage.setItem(
				TOKEN_STORAGE_KEY,
				JSON.stringify({
					token: expiredJwt,
					refresh_token: 'refresh-old',
				}),
			);

			global.fetch = jest.fn().mockResolvedValue({
				ok: true,
				json: async () => ({
					data: {
						token: refreshedJwt,
						refresh_token: 'refresh-new',
					},
				}),
			}) as unknown as typeof fetch;

			mockInvoke.mockImplementation(async (cmd: string) => {
				if (cmd === 'manager_voice_call_auth_token') return refreshedJwt;
				if (cmd === 'manager_voice_call_connect') return 'vc_conn_synced';
				return null;
			});

			const transport = createTauriVoiceTransport({
				apiBase: 'https://api.tmgr.dev',
			});

			await transport.connect({
				onMessage: jest.fn(),
				onClose: jest.fn(),
			});

			expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_auth_token', {
				forceRefresh: false,
				syncOnly: true,
			});
			expect(mockInvoke).toHaveBeenCalledWith('manager_voice_call_connect', {
				apiBase: 'https://api.tmgr.dev',
				token: refreshedJwt,
			});
		} finally {
			if (originalWindow === undefined) {
				delete g.window;
			} else {
				g.window = originalWindow;
			}
		}
	});

	it('still retries reactive 401 refresh when proactive refresh returned null', async () => {
		const expiredJwt = makeJwt(Math.floor(Date.now() / 1000) - 30);
		const freshJwt = makeJwt(Math.floor(Date.now() / 1000) + 3600);
		const refreshToken = jest
			.fn()
			.mockResolvedValueOnce(null)
			.mockResolvedValueOnce(freshJwt);

		mockInvoke
			.mockRejectedValueOnce('voice call handshake rejected (HTTP 401)')
			.mockResolvedValueOnce('vc_conn_retry_ok');

		const transport = createTauriVoiceTransport({
			apiBase: 'https://api.tmgr.dev',
			getToken: () => expiredJwt,
			refreshToken,
		});

		await transport.connect({
			onMessage: jest.fn(),
			onClose: jest.fn(),
		});

		expect(refreshToken).toHaveBeenCalledTimes(2);
		expect(mockInvoke).toHaveBeenNthCalledWith(
			2,
			'manager_voice_call_connect',
			{
				apiBase: 'https://api.tmgr.dev',
				token: freshJwt,
			},
		);
	});
});
