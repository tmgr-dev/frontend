jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: {
		get: jest.fn(),
		post: jest.fn(),
		delete: jest.fn(),
	},
}));

import axios from '@/plugins/axios';
import {
	createPersonalAccessToken,
	listPersonalAccessTokens,
	revokePersonalAccessToken,
} from '../personal-access-tokens';

const http = axios as unknown as Record<string, jest.Mock>;

beforeEach(() => jest.clearAllMocks());

describe('personal access tokens API', () => {
	it('lists tokens from data envelope', async () => {
		const items = [
			{
				id: 1,
				label: 'Claude Code — Dec 2',
				token_prefix: 'tmgr_abcd',
				created_at: '2026-12-02T10:00:00Z',
			},
		];
		http.get.mockResolvedValue({ data: { data: items } });
		await expect(listPersonalAccessTokens()).resolves.toEqual(items);
		expect(http.get).toHaveBeenCalledWith('/personal-access-tokens');
	});

	it('creates a named token and returns token + item', async () => {
		const payload = { label: 'Codex — Mac', expires_in_days: 30 };
		const created = {
			token: 'tmgr_secret_once',
			item: {
				id: 2,
				label: 'Codex — Mac',
				token_prefix: 'tmgr_secr',
				created_at: '2026-12-02T10:00:00Z',
			},
		};
		http.post.mockResolvedValue({ data: created });
		await expect(createPersonalAccessToken(payload)).resolves.toEqual(created);
		expect(http.post).toHaveBeenCalledWith('/personal-access-tokens', payload);
	});

	it('revokes a token by id', async () => {
		http.delete.mockResolvedValue({ data: {} });
		await expect(revokePersonalAccessToken(42)).resolves.toBeUndefined();
		expect(http.delete).toHaveBeenCalledWith('/personal-access-tokens/42');
	});
});
