/** @jest-environment jsdom */
import {
	createApp,
	defineComponent,
	nextTick,
	reactive,
	ref,
	type Ref,
} from 'vue';
import { activeScreen } from '../activeScreen';
import {
	createDockedSuspendApplier,
	createSuspendController,
	dockedSuspended,
	holdDockedSuspend,
	PAINT_FALLBACK_MS,
	RESTORE_DEBOUNCE_MS,
	useDockedSuspend,
} from '../dockedSuspend';
import { suspendDocked } from '../suspendDocked';

const mockRoute = reactive({ fullPath: '/ws/board' });

jest.mock('vue-router', () => ({ useRoute: () => mockRoute }));
jest.mock('../suspendDocked', () => ({
	suspendDocked: jest.fn().mockResolvedValue(undefined),
}));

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

describe('createDockedSuspendApplier', () => {
	it('sets suspended before paint and before hiding, and clears only after restore finishes', async () => {
		const events: string[] = [];
		const suspended = ref(false);
		let finishRestore!: () => void;

		const apply = createDockedSuspendApplier(
			(on) => {
				events.push(`apply:${on}:suspended=${suspended.value}`);
				if (!on) {
					return new Promise<void>((resolve) => {
						finishRestore = () => {
							events.push('restore-done');
							resolve();
						};
					});
				}
			},
			suspended,
			async () => {
				events.push(`paint:suspended=${suspended.value}`);
			},
		);

		await apply(true);
		expect(suspended.value).toBe(true);

		const restoring = apply(false);
		expect(suspended.value).toBe(true);
		finishRestore();
		await restoring;
		expect(suspended.value).toBe(false);

		expect(events).toEqual([
			'paint:suspended=true',
			'apply:true:suspended=true',
			'apply:false:suspended=true',
			'restore-done',
		]);
	});

	it('clears suspended even when restore rejects', async () => {
		const suspended = ref(true);
		const apply = createDockedSuspendApplier(
			() => Promise.reject(new Error('ipc failed')),
			suspended,
			async () => {},
		);

		await expect(apply(false)).rejects.toThrow('ipc failed');
		expect(suspended.value).toBe(false);
	});

	it('rolls back suspended when suspend rejects so backdrop cannot get stuck', async () => {
		const suspended = ref(false);
		const apply = createDockedSuspendApplier(
			() => Promise.reject(new Error('suspend failed')),
			suspended,
			async () => {},
		);

		await expect(apply(true)).rejects.toThrow('suspend failed');
		expect(suspended.value).toBe(false);
	});
});

describe('useDockedSuspend lifecycle', () => {
	const mockSuspend = suspendDocked as jest.Mock;
	const wait = (ms: number) =>
		new Promise((resolve) => setTimeout(resolve, ms));
	const cleanups: Array<() => void> = [];

	const mountHost = (id: string, open: Ref<boolean>) => {
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(
			defineComponent({
				setup() {
					useDockedSuspend(id, open);
					return () => null;
				},
			}),
		);
		app.mount(container);
		const unmount = () => {
			app.unmount();
			container.remove();
		};
		cleanups.push(unmount);
		return unmount;
	};

	beforeEach(() => {
		mockSuspend.mockReset().mockResolvedValue(undefined);
		activeScreen.value = null;
		dockedSuspended.value = false;
		mockRoute.fullPath = '/ws/board';
	});

	afterEach(async () => {
		while (cleanups.length) cleanups.pop()?.();
		await wait(RESTORE_DEBOUNCE_MS + 20);
	});

	it('suspends with backdrop when More opens on manager and restores on cancel', async () => {
		activeScreen.value = 'manager';
		const open = ref(false);
		const unmount = mountHost('rail-more', open);

		open.value = true;
		await nextTick();
		expect(dockedSuspended.value).toBe(true);
		await wait(PAINT_FALLBACK_MS + 25);
		expect(mockSuspend).toHaveBeenCalledWith(true);

		open.value = false;
		await nextTick();
		await wait(RESTORE_DEBOUNCE_MS + 30);
		expect(mockSuspend).toHaveBeenLastCalledWith(false);
		expect(dockedSuspended.value).toBe(false);

		unmount();
	});

	it('closes menu and clears backdrop when navigating from terminal to another route', async () => {
		activeScreen.value = 'terminal';
		const open = ref(false);
		const unmount = mountHost('rail-more', open);

		open.value = true;
		await nextTick();
		await wait(PAINT_FALLBACK_MS + 25);
		expect(dockedSuspended.value).toBe(true);

		mockRoute.fullPath = '/stats';
		activeScreen.value = null;
		await nextTick();
		expect(open.value).toBe(false);
		await wait(RESTORE_DEBOUNCE_MS + 30);
		expect(dockedSuspended.value).toBe(false);

		unmount();
	});

	it('suspends and restores for command-palette (Cmd+K)', async () => {
		activeScreen.value = 'outbox';
		const open = ref(false);
		const unmount = mountHost('command-palette', open);

		open.value = true;
		await nextTick();
		expect(dockedSuspended.value).toBe(true);
		await wait(PAINT_FALLBACK_MS + 25);
		expect(mockSuspend).toHaveBeenCalledWith(true);

		open.value = false;
		await nextTick();
		await wait(RESTORE_DEBOUNCE_MS + 30);
		expect(mockSuspend).toHaveBeenLastCalledWith(false);
		expect(dockedSuspended.value).toBe(false);

		unmount();
	});

	it('keeps backdrop held across async navigation via holdDockedSuspend', async () => {
		activeScreen.value = 'manager';
		const open = ref(true);
		const unmount = mountHost('command-palette', open);

		await nextTick();
		await wait(PAINT_FALLBACK_MS + 25);
		expect(dockedSuspended.value).toBe(true);

		let finishNav!: () => void;
		const navDone = holdDockedSuspend(
			'command-palette-nav',
			() =>
				new Promise<void>((resolve) => {
					finishNav = resolve;
				}),
		);
		open.value = false;
		await nextTick();
		await wait(RESTORE_DEBOUNCE_MS + 30);
		expect(dockedSuspended.value).toBe(true);

		finishNav();
		await navDone;
		await wait(RESTORE_DEBOUNCE_MS + 30);
		expect(dockedSuspended.value).toBe(false);

		unmount();
	});
});
