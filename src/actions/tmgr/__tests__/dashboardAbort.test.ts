jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: {
		get: jest.fn(),
		post: jest.fn(),
	},
}));

import {
	getActivityFeed,
	getRecentTasks,
	getUserHeatmap,
	withRetry,
} from '@/actions/tmgr/dashboard';
import $axios from '@/plugins/axios';

const axiosGet = $axios.get as jest.Mock;

describe('dashboard actions abort & timeout handling', () => {
	beforeEach(() => {
		jest.clearAllMocks();
	});

	it('marks aborted dashboard requests as cancelled without logging errors', async () => {
		const errorSpy = jest.spyOn(console, 'error').mockImplementation(() => {});
		const controller = new AbortController();
		axiosGet.mockRejectedValueOnce({
			code: 'ERR_CANCELED',
			name: 'CanceledError',
		});

		try {
			const result = await getUserHeatmap(
				149,
				{ year: 2026 },
				{ signal: controller.signal },
			);

			expect(result.success).toBe(false);
			expect(result.cancelled).toBe(true);
			expect(result.error).toBeUndefined();
			expect(axiosGet).toHaveBeenCalledWith(
				'/workspaces/149/dashboard/heatmap',
				expect.objectContaining({ signal: controller.signal }),
			);
			expect(errorSpy).not.toHaveBeenCalled();
		} finally {
			errorSpy.mockRestore();
		}
	});

	it('classifies 30s client timeout as timeout error instead of offline network error', async () => {
		const errorSpy = jest.spyOn(console, 'error').mockImplementation(() => {});
		axiosGet.mockRejectedValueOnce({
			code: 'ECONNABORTED',
			message: 'timeout of 30000ms exceeded',
			config: { method: 'get', url: '/workspaces/149/dashboard/activities' },
		});

		try {
			const result = await getActivityFeed(149, { page: 1 });

			expect(result.success).toBe(false);
			expect(result.cancelled).toBeUndefined();
			expect(result.error?.type).toBe('timeout');
			expect(result.error?.recoverable).toBe(true);
			expect(errorSpy).toHaveBeenCalledTimes(1);
		} finally {
			errorSpy.mockRestore();
		}
	});

	it('stops withRetry immediately when aborted during backoff so no duplicate dashboard requests fire after unmount', async () => {
		const errorSpy = jest.spyOn(console, 'error').mockImplementation(() => {});
		const controller = new AbortController();

		axiosGet.mockRejectedValue({
			code: 'ECONNABORTED',
			message: 'timeout of 30000ms exceeded',
		});

		try {
			const pending = withRetry(
				() => getRecentTasks(149, { limit: 10 }, { signal: controller.signal }),
				3,
				5000,
				true,
				controller.signal,
			);

			// Wait for the first attempt to fail and enter retry backoff, then simulate unmount.
			await new Promise((resolve) => setTimeout(resolve, 10));
			expect(axiosGet).toHaveBeenCalledTimes(1);

			controller.abort();
			const result = await pending;

			expect(result.cancelled).toBe(true);
			expect(result.success).toBe(false);
			expect(axiosGet).toHaveBeenCalledTimes(1);
		} finally {
			errorSpy.mockRestore();
		}
	});
});
