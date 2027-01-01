jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: { post: jest.fn() },
}));
jest.mock('@/store', () => ({
	__esModule: true,
	default: { state: {}, getters: {}, commit: jest.fn() },
}));

import $axios from '@/plugins/axios';
import { bindUserEmail, confirmBindEmail, hasPlaceholderEmail } from '../user';

beforeEach(() => {
	jest.clearAllMocks();
});

describe('email binding actions', () => {
	test('bindUserEmail posts to user/email/bind and returns payload data', async () => {
		const payload = { pending_email: 'user@example.com', sent: true };
		($axios.post as jest.Mock).mockResolvedValueOnce({
			data: { data: payload },
		});

		const result = await bindUserEmail('user@example.com');

		expect($axios.post).toHaveBeenCalledWith('user/email/bind', {
			email: 'user@example.com',
		});
		expect(result).toEqual(payload);
	});

	test('confirmBindEmail posts to auth/email/bind/confirm and returns payload data', async () => {
		const payload = { email: 'user@example.com', verified: true };
		($axios.post as jest.Mock).mockResolvedValueOnce({
			data: { data: payload },
		});

		const result = await confirmBindEmail('sample-bind-token');

		expect($axios.post).toHaveBeenCalledWith('auth/email/bind/confirm', {
			token: 'sample-bind-token',
		});
		expect(result).toEqual(payload);
	});

	test('hasPlaceholderEmail detects flag and .placeholder.email fallback', () => {
		expect(
			hasPlaceholderEmail({
				has_placeholder_email: true,
				email: 'user@example.com',
			}),
		).toBe(true);
		expect(
			hasPlaceholderEmail({
				has_placeholder_email: false,
				email: 'tg123@telegram.placeholder.email',
			}),
		).toBe(true);
		expect(
			hasPlaceholderEmail({
				has_placeholder_email: false,
				email: 'user@example.com',
			}),
		).toBe(false);
		expect(hasPlaceholderEmail(null)).toBe(false);
	});
});
