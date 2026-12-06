const listen = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({
	listen: (...args: unknown[]) => listen(...args),
}));

import { installRecorderOpenRouting, takePendingOpen } from '../openRouting';

const handlers: Record<string, (message: { payload: { id: string } }) => void> =
	{};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const fakeRouter = (name: string | null) => ({
	currentRoute: { value: { name } },
	push: jest.fn().mockResolvedValue(undefined),
});

beforeEach(() => {
	listen.mockReset();
	listen.mockImplementation(
		async (
			eventName: string,
			callback: (message: { payload: { id: string } }) => void,
		) => {
			handlers[eventName] = callback;
			return () => undefined;
		},
	);
	takePendingOpen();
});

describe('recorder open routing', () => {
	it('navigates to Meetings and queues the request when the page is closed', async () => {
		const router = fakeRouter('Home');
		installRecorderOpenRouting(router as never);
		await flush();
		handlers['recorder://open-insights']({ payload: { id: 'r1' } });
		expect(router.push).toHaveBeenCalledWith({ name: 'Meetings' });
		expect(takePendingOpen()).toEqual({ id: 'r1', insights: true });
		expect(takePendingOpen()).toBeNull();
	});

	it('queues a plain open request without insights', async () => {
		const router = fakeRouter('Home');
		installRecorderOpenRouting(router as never);
		await flush();
		handlers['recorder://open-meetings']({ payload: { id: 'r2' } });
		expect(takePendingOpen()).toEqual({ id: 'r2', insights: false });
	});

	it('leaves the request to the Meetings page when it is already open', async () => {
		const router = fakeRouter('Meetings');
		installRecorderOpenRouting(router as never);
		await flush();
		handlers['recorder://open-meetings']({ payload: { id: 'r3' } });
		expect(router.push).not.toHaveBeenCalled();
		expect(takePendingOpen()).toBeNull();
	});
});
