/** @jest-environment jsdom */
import { activeScreen } from '@/components/desktop/rail/activeScreen';
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick } from 'vue';

const mockOpenTimerTask = jest.fn();
const mockStop = jest.fn();
const mockCommit = jest.fn();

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
		DropdownMenu: passthrough,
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
const mount = async (tasks: unknown[], side = 'top') => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	createApp(load(), { tasks, side }).use(i18n).mount(container);
	await nextTick();
	return container;
};

beforeEach(async () => {
	jest.useFakeTimers().setSystemTime(NOW * 1000);
	jest.clearAllMocks();
	await setLocale('en', { persist: false });
});
afterEach(() => {
	activeScreen.value = null;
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
