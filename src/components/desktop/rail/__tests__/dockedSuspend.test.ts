import { createSuspendController } from '../dockedSuspend';

jest.mock('vue-router', () => ({ useRoute: () => ({ fullPath: '/' }) }));
jest.mock('../suspendDocked', () => ({ suspendDocked: jest.fn() }));

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('createSuspendController', () => {
	it('suspends on first owner and restores after the last release', async () => {
		const apply = jest.fn();
		const c = createSuspendController(apply, 0);
		c.acquire('a');
		c.acquire('b');
		c.release('a');
		await flush();
		expect(apply.mock.calls).toEqual([[true]]);
		c.release('b');
		await flush();
		expect(apply.mock.calls).toEqual([[true], [false]]);
	});

	it('sweep restores when no owner menu is open any more', async () => {
		const apply = jest.fn();
		const c = createSuspendController(apply, 0);
		c.acquire('a');
		c.acquire('b');
		c.sweep((id) => id === 'a');
		await flush();
		expect(c.size()).toBe(1);
		c.sweep(() => false);
		await flush();
		expect(apply.mock.calls).toEqual([[true], [false]]);
	});

	it('releaseAll always ends unsuspended and calls stay ordered', async () => {
		const order: boolean[] = [];
		const c = createSuspendController(async (on) => {
			await new Promise((resolve) => setTimeout(resolve, on ? 20 : 0));
			order.push(on);
		}, 0);
		c.acquire('a');
		c.releaseAll();
		c.acquire('a');
		c.releaseAll();
		await new Promise((resolve) => setTimeout(resolve, 250));
		expect(order[order.length - 1]).toBe(false);
		expect(order).toEqual([true, false, true, false]);
	});

	it('survives a failing apply', async () => {
		const apply = jest.fn().mockRejectedValueOnce(new Error('x'));
		const c = createSuspendController(apply, 0);
		c.acquire('a');
		c.release('a');
		await flush();
		expect(apply.mock.calls).toEqual([[true], [false]]);
	});

	it('does not restore between two menus handing over within the debounce', async () => {
		const apply = jest.fn();
		const c = createSuspendController(apply, 30);
		c.acquire('a');
		c.release('a');
		c.acquire('b');
		await new Promise((resolve) => setTimeout(resolve, 60));
		expect(apply.mock.calls).toEqual([[true]]);
		c.release('b');
		await new Promise((resolve) => setTimeout(resolve, 60));
		expect(apply.mock.calls).toEqual([[true], [false]]);
	});

	it('releaseAll restores immediately', async () => {
		const apply = jest.fn();
		const c = createSuspendController(apply, 1000);
		c.acquire('a');
		c.releaseAll();
		await flush();
		expect(apply.mock.calls).toEqual([[true], [false]]);
	});
});
