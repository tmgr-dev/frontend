import { planConnect } from '../connectPlan';

const deps = (over = {}) => ({
	getUser: jest.fn().mockResolvedValue({ has_smart_device_token: false }),
	...over,
});

describe('planConnect', () => {
	it('mints for a user without a token', async () => {
		const d = deps();
		expect(await planConnect(d)).toBe('mint');
	});

	it('mints a fresh named PAT even when a legacy or existing token exists', async () => {
		const d = deps({
			getUser: jest.fn().mockResolvedValue({ has_smart_device_token: true }),
		});
		expect(await planConnect(d)).toBe('mint');
	});

	it('never mints when the user cannot be loaded', async () => {
		const d = deps({ getUser: jest.fn().mockRejectedValue(new Error('boom')) });
		expect(await planConnect(d)).toBe('user-error');
	});
});
