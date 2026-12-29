import axios from 'axios';
import {
	formatApiError,
	isAbortError,
	isNetworkError,
	isTimeoutError,
	reportApiError,
} from '@/utils/apiError';
import { createAbortableScope } from '@/utils/requestSequence';

describe('apiError helpers', () => {
	it('detects abort and cancellation errors', () => {
		expect(isAbortError(new axios.CanceledError('canceled'))).toBe(true);
		expect(isAbortError({ code: 'ERR_CANCELED' })).toBe(true);
		expect(isAbortError({ name: 'AbortError' })).toBe(true);
		expect(isAbortError({ name: 'CanceledError' })).toBe(true);
		expect(isAbortError({ code: 'ECONNABORTED' })).toBe(false);
		expect(isAbortError(new Error('boom'))).toBe(false);
		expect(isAbortError(null)).toBe(false);
	});

	it('detects client and HTTP timeout errors without matching aborts', () => {
		expect(
			isTimeoutError({
				code: 'ECONNABORTED',
				message: 'timeout of 30000ms exceeded',
			}),
		).toBe(true);
		expect(isTimeoutError({ code: 'ETIMEDOUT' })).toBe(true);
		expect(isTimeoutError({ response: { status: 408 } })).toBe(true);
		expect(isTimeoutError({ response: { status: 504 } })).toBe(true);
		expect(isTimeoutError({ code: 'ERR_CANCELED', message: 'timeout' })).toBe(
			false,
		);
		expect(isTimeoutError({ response: { status: 500 } })).toBe(false);
	});

	it('detects network errors separately from timeouts and aborts', () => {
		expect(isNetworkError({ code: 'ERR_NETWORK' })).toBe(true);
		expect(isNetworkError({ message: 'Network Error' })).toBe(true);
		expect(isNetworkError({ code: 'ECONNABORTED' })).toBe(false);
		expect(isNetworkError({ code: 'ERR_CANCELED' })).toBe(false);
	});

	it('formats timeout, network, server, and fallback messages', () => {
		const translate = (key: string) => `t:${key}`;

		expect(
			formatApiError({ code: 'ECONNABORTED' }, 'Fallback', translate),
		).toBe('t:common.errors.timeout');
		expect(
			formatApiError({ code: 'ERR_NETWORK' }, 'Fallback', translate),
		).toBe('t:common.errors.network');
		expect(
			formatApiError(
				{ response: { status: 500, data: { message: 'Server busy' } } },
				'Fallback',
				translate,
			),
		).toBe('Server busy');
		expect(formatApiError(new Error('unknown'), 'Fallback', translate)).toBe(
			'Fallback',
		);
	});

	it('reports non-abort errors via console.error and ignores aborts', () => {
		const spy = jest.spyOn(console, 'error').mockImplementation(() => {});
		try {
			reportApiError('test', { code: 'ERR_CANCELED' });
			expect(spy).not.toHaveBeenCalled();

			reportApiError('TasksListPage.loadTasks', {
				code: 'ECONNABORTED',
				message: 'timeout of 30000ms exceeded',
				config: { method: 'get', url: 'tasks/current' },
			});
			expect(spy).toHaveBeenCalledTimes(1);
			expect(spy.mock.calls[0][0]).toContain(
				'[tmgr:TasksListPage.loadTasks] timeout GET tasks/current',
			);
		} finally {
			spy.mockRestore();
		}
	});
});

describe('createAbortableScope', () => {
	it('aborts previous signal when starting a new request and on dispose', () => {
		const scope = createAbortableScope();
		const first = scope.nextSignal();
		expect(first.aborted).toBe(false);

		const second = scope.nextSignal();
		expect(first.aborted).toBe(true);
		expect(second.aborted).toBe(false);

		scope.dispose();
		expect(second.aborted).toBe(true);
		expect(scope.isDisposed()).toBe(true);

		const afterDispose = scope.nextSignal();
		expect(afterDispose.aborted).toBe(true);
	});
});
