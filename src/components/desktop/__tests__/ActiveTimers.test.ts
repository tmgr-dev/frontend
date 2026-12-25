/** @jest-environment jsdom */
import { activeScreen } from '@/components/desktop/rail/activeScreen';
import {
	dockedSuspended,
	RESTORE_DEBOUNCE_MS,
} from '@/components/desktop/rail/dockedSuspend';
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, reactive, ref } from 'vue';

const mockOpenTimerTask = jest.fn();
const mockStop = jest.fn();
const mockCommit = jest.fn();
const mockSuspendDocked = jest.fn();
const mockRoute = reactive({ fullPath: '/cloud/list' });
let dropdownEmitOpen: ((open: boolean) => void) | null = null;

jest.mock('vue-router', () => ({
	useRoute: () => mockRoute,
}));
jest.mock('@/components/desktop/rail/suspendDocked', () => ({
	suspendDocked: (...a: unknown[]) => mockSuspendDocked(...a),
}));
jest.mock('@/router', () => ({
	__esModule: true,
	default: { currentRoute: { value: { name: 'Notifications', params: {} } } },
}));
jest.mock('@/store', () => ({
	__esModule: true,
	default: { commit: (...a: unknown[]) => mockCommit(...a) },
}));
jest.mock('@/actions/tmgr/tasks', () => ({
	stopTaskTimeCounter: (...a: unknown[]) => mockStop(...a),
}));
jest.mock('@/utils/openTaskInWorkspace', () => ({
	openTimerTask: (...a: unknown[]) => mockOpenTimerTask(...a),
}));
jest.mock('lucide-vue-next', () => ({
	Square: { render: () => null },
}));
jest.mock('@/components/ui/dropdown-menu', () => {
	const { h } = jest.requireActual('vue');
	const passthrough = {
		render(this: any) {
			return h('div', null, this.$slots.default?.());
		},
	};
	return {
		DropdownMenu: {
			props: { open: Boolean },
			emits: ['update:open'],
			setup(props: any, { emit, slots }: any) {
				dropdownEmitOpen = (value: boolean) => emit('update:open', value);
				return () =>
					h('div', { 'data-open': String(props.open) }, slots.default?.());
			},
		},
		DropdownMenuContent: passthrough,
		DropdownMenuItem: {
			render(this: any) {
				return h(
					'div',
					{ 'data-testid': 'item', onClick: this.$attrs.onSelect },
					this.$slots.default?.(),
				);
			},
		},
		DropdownMenuTrigger: passthrough,
	};
});

const load = () => {
	const filename = join(__dirname, '../ActiveTimers.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'active-timers' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'active-timers',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const run = (code: string) => {
		const mod = { exports: {} as Record<string, any> };
		new Function(
			'require',
			'module',
			'exports',
			ts.transpileModule(code, {
				compilerOptions: {
					module: ts.ModuleKind.CommonJS,
					target: ts.ScriptTarget.ES2020,
				},
			}).outputText,
		)(require, mod, mod.exports);
		return mod.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const NOW = 10_000;
const mountedApps: Array<ReturnType<typeof createApp>> = [];

const mount = async (tasks: unknown[], side = 'top') => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	const app = createApp(load(), { tasks, side });
	app.use(i18n).mount(container);
	mountedApps.push(app);
	await nextTick();
	return container;
};

const flushTimersAndMicrotasks = async (ms = 0) => {
	await nextTick();
	for (let i = 0; i < 4; i++) await Promise.resolve();
	if (ms > 0) jest.advanceTimersByTime(ms);
	for (let i = 0; i < 6; i++) await Promise.resolve();
	await nextTick();
};

beforeEach(async () => {
	jest.useFakeTimers().setSystemTime(NOW * 1000);
	jest.clearAllMocks();
	mockSuspendDocked.mockResolvedValue(undefined);
	dropdownEmitOpen = null;
	dockedSuspended.value = false;
	await setLocale('en', { persist: false });
});
afterEach(async () => {
	while (mountedApps.length) mountedApps.pop()?.unmount();
	await flushTimersAndMicrotasks(RESTORE_DEBOUNCE_MS + 50);
	activeScreen.value = null;
	dockedSuspended.value = false;
	jest.useRealTimers();
	document.body.innerHTML = '';
});

const task = (id: number, title: string, common: number, started = 0) => ({
	id,
	title,
	workspace_id: 1,
	common_time: common,
	start_time: started,
});

test('one task shows its title and elapsed time', async () => {
	const c = await mount([task(1, 'Write docs', 65, NOW - 5)]);
	const btn = c.querySelector('[data-testid="active-timers-single"]')!;
	expect(btn.textContent).toContain('Write docs');
	expect(btn.textContent).toContain('00:01:10');
});

test('several tasks show the count and the summed time, ticking live', async () => {
	const c = await mount([task(1, 'A', 60, NOW), task(2, 'B', 30, NOW)]);
	const btn = c.querySelector('[data-testid="active-timers-multi"]')!;
	expect(btn.textContent).toContain('2 active');
	expect(btn.textContent).toContain('00:01:30');
	jest.advanceTimersByTime(10_000);
	await nextTick();
	expect(btn.textContent).toContain('00:01:50');
});

test('the list opens upward in the bottom bar and downward at the top', async () => {
	const up = await mount([task(1, 'A', 0), task(2, 'B', 0)], 'top');
	expect(
		up
			.querySelector('[data-testid="active-timers-list"]')!
			.getAttribute('side'),
	).toBe('top');
	document.body.innerHTML = '';
	const down = await mount([task(1, 'A', 0), task(2, 'B', 0)], 'bottom');
	expect(
		down
			.querySelector('[data-testid="active-timers-list"]')!
			.getAttribute('side'),
	).toBe('bottom');
});

test('selecting a task hands it to the routing decision with activeScreen', async () => {
	activeScreen.value = 'manager';
	const c = await mount([task(1, 'A', 0), task(2, 'B', 0)]);
	(c.querySelectorAll('[data-testid="item"]')[1] as HTMLElement).click();
	expect(mockOpenTimerTask.mock.calls[0][0].id).toBe(2);
	expect(mockOpenTimerTask.mock.calls[0][3]).toEqual({
		name: 'Notifications',
		params: {},
	});
	expect(mockOpenTimerTask.mock.calls[0][4]).toBe('manager');
});

test('clicking a single active timer pill on a docked screen keeps it visible and routes with activeScreen', async () => {
	activeScreen.value = 'manager';
	const c = await mount([task(1, 'Write docs', 65, NOW - 5)]);
	const btn = c.querySelector(
		'[data-testid="active-timers-single"]',
	) as HTMLElement;
	btn.click();
	await nextTick();
	expect(mockOpenTimerTask.mock.calls[0][0].id).toBe(1);
	expect(mockOpenTimerTask.mock.calls[0][4]).toBe('manager');
	expect(
		c.querySelector('[data-testid="active-timers-single"]'),
	).not.toBeNull();
});

test('multi-timer dropdown suspends docked webview while open and restores on close', async () => {
	activeScreen.value = 'manager';
	await mount([task(1, 'A', 0), task(2, 'B', 0)], 'bottom');

	dropdownEmitOpen?.(true);
	await flushTimersAndMicrotasks(50);
	expect(dockedSuspended.value).toBe(true);
	expect(mockSuspendDocked).toHaveBeenCalledWith(true);

	dropdownEmitOpen?.(false);
	await flushTimersAndMicrotasks(RESTORE_DEBOUNCE_MS + 20);
	expect(mockSuspendDocked).toHaveBeenLastCalledWith(false);
	expect(dockedSuspended.value).toBe(false);
});

test('multi-timer dropdown releases docked suspend if task count drops to 1 while open', async () => {
	activeScreen.value = 'manager';
	const tasksRef = ref([task(1, 'A', 0), task(2, 'B', 0)]);
	const container = document.createElement('div');
	document.body.appendChild(container);
	const ActiveTimersComp = load();
	const { h } = jest.requireActual('vue');
	const app = createApp({
		render: () =>
			h(ActiveTimersComp, { tasks: tasksRef.value, side: 'bottom' }),
	});
	app.use(i18n).mount(container);
	mountedApps.push(app);
	await nextTick();

	dropdownEmitOpen?.(true);
	await flushTimersAndMicrotasks(50);
	expect(dockedSuspended.value).toBe(true);

	tasksRef.value = [task(1, 'A', 0)];
	await flushTimersAndMicrotasks(RESTORE_DEBOUNCE_MS + 20);
	expect(mockSuspendDocked).toHaveBeenLastCalledWith(false);
	expect(dockedSuspended.value).toBe(false);
});
