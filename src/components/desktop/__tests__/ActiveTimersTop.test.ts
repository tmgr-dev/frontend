/** @jest-environment jsdom */
import { activeScreen } from '@/components/desktop/rail/activeScreen';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick } from 'vue';

const activeTimersStub = {
	__esModule: true,
	default: {
		props: ['tasks', 'side'],
		render(this: any) {
			return h('div', {
				'data-testid': 'active-timers-stub',
				'data-side': this.side,
				'data-count': String(this.tasks?.length ?? 0),
			});
		},
	},
};

const load = () => {
	const filename = join(__dirname, '../ActiveTimersTop.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'active-timers-top' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'active-timers-top',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const localRequire = (specifier: string) => {
		if (specifier === './ActiveTimers.vue') return activeTimersStub;
		if (specifier === './rail/activeScreen') {
			return require('../rail/activeScreen');
		}
		return require(specifier);
	};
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
		)(localRequire, mod, mod.exports);
		return mod.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const mount = async (tasks: unknown[], props: Record<string, unknown> = {}) => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	createApp(load(), { tasks, ...props }).mount(container);
	await nextTick();
	return container;
};

afterEach(() => {
	activeScreen.value = null;
	document.body.innerHTML = '';
});

const sampleTask = {
	id: 1,
	title: '21.12.2026 Mon',
	workspace_id: 1,
	common_time: 12626,
	start_time: 0,
};

test('renders in flex flow without fixed positioning so it cannot overlap header actions', async () => {
	const c = await mount([sampleTask]);
	const pill = c.querySelector('[data-testid="active-timers-top"]');
	expect(pill).not.toBeNull();
	const classes = pill!.className.split(/\s+/);
	expect(classes).not.toContain('fixed');
	expect(classes).not.toContain('absolute');
	expect(classes).toContain('min-w-0');
	expect(classes).toContain('shrink');
	const stub = c.querySelector('[data-testid="active-timers-stub"]');
	expect(stub?.getAttribute('data-side')).toBe('bottom');
	expect(stub?.getAttribute('data-count')).toBe('1');
});

test('hides when no timers are active or when a docked screen bar is active', async () => {
	const empty = await mount([]);
	expect(empty.querySelector('[data-testid="active-timers-top"]')).toBeNull();

	activeScreen.value = 'manager';
	const docked = await mount([sampleTask]);
	expect(docked.querySelector('[data-testid="active-timers-top"]')).toBeNull();
});

test('docked variant renders the same pill while a docked screen is active', async () => {
	activeScreen.value = 'manager';
	const c = await mount([sampleTask], { docked: true });
	expect(c.querySelector('[data-testid="active-timers-top"]')).not.toBeNull();
	expect(
		c
			.querySelector('[data-testid="active-timers-stub"]')
			?.getAttribute('data-count'),
	).toBe('1');
});

test('desktop header places ActiveTimersTop in flex flow between page actions and right controls', () => {
	const sidebarSrc = readFileSync(
		join(__dirname, '../../general/CustomSidebar.vue'),
		'utf8',
	);
	const headerMatch = sidebarSrc.match(/<header[\s\S]*?<\/header>/);
	expect(headerMatch).not.toBeNull();
	const header = headerMatch![0];
	const actionsIdx = header.indexOf('id="page-header-actions"');
	const timerIdx = header.indexOf('<ActiveTimersTop');
	const bellIdx = header.indexOf('<NotificationBell');
	expect(actionsIdx).toBeGreaterThan(-1);
	expect(timerIdx).toBeGreaterThan(actionsIdx);
	expect(bellIdx).toBeGreaterThan(timerIdx);

	const appSrc = readFileSync(join(__dirname, '../../../App.vue'), 'utf8');
	expect(appSrc).toContain('<CustomSidebar :active-tasks="shownActiveTasks">');
	expect(appSrc).not.toContain('<ActiveTimersTop');
});
