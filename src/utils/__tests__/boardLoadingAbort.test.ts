import { createBoardLoader } from '@/utils/boardLoading';

describe('createBoardLoader cancellation and retry resilience', () => {
	it('aborts in-flight board fetch on dispose without surfacing an error', async () => {
		const signals: AbortSignal[] = [];
		const apply = jest.fn();
		const onError = jest.fn();
		const busy = jest.fn();

		let rejectFetch!: (reason: unknown) => void;
		const loader = createBoardLoader(
			(signal) => {
				signals.push(signal);
				return new Promise((_resolve, reject) => {
					rejectFetch = reject;
					signal.addEventListener('abort', () => {
						reject({ code: 'ERR_CANCELED', name: 'CanceledError' });
					});
				});
			},
			apply,
			onError,
			busy,
		);

		const pending = loader.run();
		expect(signals).toHaveLength(1);
		expect(signals[0].aborted).toBe(false);

		loader.dispose();
		expect(signals[0].aborted).toBe(true);
		rejectFetch({ code: 'ERR_CANCELED', name: 'CanceledError' });
		await pending;

		expect(apply).not.toHaveBeenCalled();
		expect(onError).not.toHaveBeenCalled();
	});

	it('aborts superseded request and surfaces timeout error for retry', async () => {
		const signals: AbortSignal[] = [];
		const apply = jest.fn();
		const onError = jest.fn();
		const busy = jest.fn();

		let attempt = 0;
		const loader = createBoardLoader(
			(signal) => {
				signals.push(signal);
				attempt += 1;
				if (attempt === 1) {
					return new Promise((_resolve, reject) => {
						signal.addEventListener('abort', () => {
							reject({ code: 'ERR_CANCELED' });
						});
					});
				}
				return Promise.reject({
					code: 'ECONNABORTED',
					message: 'timeout of 30000ms exceeded',
				});
			},
			apply,
			onError,
			busy,
		);

		const first = loader.run();
		const second = loader.run();
		await Promise.all([first, second]);

		expect(signals[0].aborted).toBe(true);
		expect(signals[1].aborted).toBe(false);
		expect(apply).not.toHaveBeenCalled();
		expect(onError).toHaveBeenCalledTimes(1);
		expect(onError.mock.calls[0][0]).toMatchObject({ code: 'ECONNABORTED' });
		expect(busy).toHaveBeenLastCalledWith(false);
	});
});
