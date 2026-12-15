import $axios from '@/plugins/axios';

export interface PersonalAccessTokenItem {
	id: number | string;
	label: string;
	token_prefix: string;
	scopes?: string[] | null;
	last_used_at?: string | null;
	expires_at?: string | null;
	revoked_at?: string | null;
	created_at: string;
}

export interface CreatePersonalAccessTokenPayload {
	label: string;
	scopes?: string[];
	expires_in_days?: number | null;
}

export interface CreatePersonalAccessTokenResponse {
	token: string;
	item: PersonalAccessTokenItem;
}

export const listPersonalAccessTokens = async (): Promise<
	PersonalAccessTokenItem[]
> => {
	const { data } = await $axios.get('/personal-access-tokens');
	return Array.isArray(data?.data)
		? data.data
		: Array.isArray(data)
			? data
			: [];
};

export const createPersonalAccessToken = async (
	payload: CreatePersonalAccessTokenPayload,
): Promise<CreatePersonalAccessTokenResponse> => {
	const { data } = await $axios.post('/personal-access-tokens', payload);
	return (data?.data ?? data) as CreatePersonalAccessTokenResponse;
};

export const revokePersonalAccessToken = async (
	id: number | string,
): Promise<void> => {
	await $axios.delete(
		`/personal-access-tokens/${encodeURIComponent(String(id))}`,
	);
};
