/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, ref, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import type { ManagerMachine, RoomInfo, SubagentNode } from '../types';

const mockSessionSubagents = jest.fn<Promise<SubagentNode[]>, [string]>();

jest.mock('../api', () => ({
	managerSessionSubagents: (session: string) => mockSessionSubagents(session),
}));

const dir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(dir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === '../api') return require('../api');
	if (id === '../hierarchy') return require('../hierarchy');
	if (id === '../types') return require('../types');
	if (id === '../sessionTitle') return require('../sessionTitle');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const flush = async () => {
	await Promise.resolve();
	await nextTick();
	await Promise.resolve();
	await nextTick();
};

describe('HierarchyTab', () => {
	beforeEach(() => {
		mockSessionSubagents.mockReset();
	});

	it('renders focused ancestor chain + nested subagents and toggles to All machines', async () => {
		const now = Date.now();
		mockSessionSubagents.mockResolvedValue([
			{
				id: 'sub-1',
				role: 'Frontend Lead',
				agent: 'agy',
				status: 'running',
				model: 'gemini-4-neon-medium',
				started_at_ms: now - 30_000,
				last_step_ms: now - 5_000,
				last_summary: 'Editing HierarchyTab.vue',
			},
			{
				id: 'sub-2',
				parent_id: 'sub-1',
				role: 'Locale Checker',
				agent: 'agy',
				status: 'idle',
				model: 'flash',
				started_at_ms: now - 120_000,
				last_step_ms: now - 90_000,
				last_summary: 'Checked ru/en locales',
			},
		]);

		const machines: ManagerMachine[] = [
			{ machine: 'macbook', role: 'top', label: 'MacBook' },
			{ machine: 'studio', role: 'sub', label: 'Mac Studio' },
		];
		const rooms: RoomInfo[] = [
			{ room: { kind: 'manager', machine: 'macbook' }, title: 'Main Manager' },
			{
				room: { kind: 'session', machine: 'macbook', session: 's_unrelated_1' },
				title: 'Unrelated Mac Session',
				agent: 'codex',
			},
			{ room: { kind: 'manager', machine: 'studio' }, title: 'Studio Manager' },
			{
				room: { kind: 'session', machine: 'studio', session: 's_main' },
				title: 'TMGR-MAIN',
				agent: 'agy',
				state: 'working',
			},
			{
				room: { kind: 'session', machine: 'studio', session: 's_unrelated_2' },
				title: 'Unrelated Studio Sibling',
				agent: 'claude',
			},
		];

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp(load('HierarchyTab'), {
			rooms,
			machines,
			activeKey: 'session:studio:s_main',
		});
		app.use(i18n);
		app.mount(host);
		await flush();

		expect(mockSessionSubagents).toHaveBeenCalledWith('s_main');
		const text = host.textContent ?? '';
		expect(text).toContain('Main Manager');
		expect(text).toContain('Studio Manager');
		expect(text).toContain('TMGR-MAIN');
		expect(text).not.toContain('Unrelated Mac Session');
		expect(text).not.toContain('Unrelated Studio Sibling');

		expect(text).toContain('Frontend Lead');
		expect(text).toContain('gemini-4-neon-medium');
		expect(text).toContain('Locale Checker');

		// Click first subagent row to expand its last_summary preview
		const subRow = host.querySelector<HTMLButtonElement>('.hsub-row');
		expect(subRow).not.toBeNull();
		expect(host.textContent).not.toContain('Editing HierarchyTab.vue');
		subRow!.click();
		await flush();
		expect(host.textContent).toContain('Editing HierarchyTab.vue');

		// Toggle to "All machines" -> sibling sessions appear
		const buttons = Array.from(
			host.querySelectorAll<HTMLButtonElement>('.hier-seg-btn'),
		);
		const allBtn = buttons.find((b) => b.textContent?.includes('All machines'));
		expect(allBtn).toBeDefined();
		allBtn!.click();
		await flush();

		const allText = host.textContent ?? '';
		expect(allText).toContain('Unrelated Mac Session');
		expect(allText).toContain('Unrelated Studio Sibling');

		app.unmount();
		host.remove();
	});

	it('separates active vs expired subagents, collapses expired by default, and resets on session switch', async () => {
		const now = Date.now();
		const MIN = 60_000;
		const DAY = 24 * 60 * MIN;

		mockSessionSubagents.mockImplementation(async (session) => {
			if (session === 's_main') {
				return [
					{
						id: 'old-7d',
						role: 'Old 7d Worker',
						agent: 'agy',
						status: 'done',
						last_step_ms: now - 7 * DAY,
					},
					{
						id: 'fresh-1m',
						role: 'Fresh Finished Worker',
						agent: 'agy',
						status: 'done',
						last_step_ms: now - 1 * MIN,
					},
					{
						id: 'old-6d',
						role: 'Old 6d Worker',
						agent: 'agy',
						status: 'idle',
						last_step_ms: now - 6 * DAY,
					},
					{
						id: 'live-now',
						role: 'Live Running Worker',
						agent: 'agy',
						status: 'running',
						last_step_ms: now - 10_000,
					},
				];
			}
			return [
				{
					id: 's2-old',
					role: 'Historical Worker',
					agent: 'agy',
					status: 'done',
					last_step_ms: now - 6 * DAY,
				},
			];
		});

		const machines: ManagerMachine[] = [
			{ machine: 'macbook', role: 'top', label: 'MacBook' },
		];
		const rooms: RoomInfo[] = [
			{ room: { kind: 'manager', machine: 'macbook' }, title: 'Main Manager' },
			{
				room: { kind: 'session', machine: 'macbook', session: 's_main' },
				title: 'Session One',
				agent: 'agy',
				state: 'working',
			},
			{
				room: { kind: 'session', machine: 'macbook', session: 's_second' },
				title: 'Session Two',
				agent: 'agy',
				state: 'idle',
			},
		];

		const activeKey = ref('session:macbook:s_main');
		const HierarchyTab = load('HierarchyTab');
		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp({
			components: { HierarchyTab },
			setup: () => ({ rooms, machines, activeKey }),
			template:
				'<HierarchyTab :rooms="rooms" :machines="machines" :active-key="activeKey" />',
		});
		app.use(i18n);
		app.mount(host);
		await flush();

		// Active subagents are visible and sorted newest-first; expired are collapsed
		const activeRoles = Array.from(
			host.querySelectorAll('.hsub-list-active .hsub-role'),
		).map((el) => el.textContent);
		expect(activeRoles).toEqual([
			'Live Running Worker',
			'Fresh Finished Worker',
		]);
		expect(host.querySelector('.hsub-count')?.textContent?.trim()).toBe('2');
		expect(host.textContent).not.toContain('Old 6d Worker');
		expect(host.textContent).not.toContain('Old 7d Worker');

		const toggle = host.querySelector<HTMLButtonElement>(
			'.hsub-expired-toggle',
		);
		expect(toggle).not.toBeNull();
		expect(toggle!.getAttribute('aria-expanded')).toBe('false');
		expect(toggle!.textContent).toContain('▸');
		expect(toggle!.textContent).toContain('Expired');
		expect(toggle!.textContent).toContain('(2)');

		// Expand expired section -> newest-first with dimmed styling
		toggle!.click();
		await flush();
		expect(toggle!.getAttribute('aria-expanded')).toBe('true');
		expect(toggle!.textContent).toContain('▾');
		const expiredRoles = Array.from(
			host.querySelectorAll('.hsub-list-expired .hsub-role'),
		).map((el) => el.textContent);
		expect(expiredRoles).toEqual(['Old 6d Worker', 'Old 7d Worker']);
		expect(
			host.querySelectorAll('.hsub-list-expired .hsub-row.is-expired').length,
		).toBe(2);

		// Switch session -> expired toggle resets to collapsed, and 0 active shows subtle hint
		activeKey.value = 'session:macbook:s_second';
		await flush();
		expect(mockSessionSubagents).toHaveBeenCalledWith('s_second');
		expect(host.textContent).toContain('No active subagents');
		expect(host.querySelector('.hsub-count')?.classList.contains('muted')).toBe(
			true,
		);
		expect(host.querySelector('.hsub-count')?.textContent?.trim()).toBe('1');
		const nextToggle = host.querySelector<HTMLButtonElement>(
			'.hsub-expired-toggle',
		);
		expect(nextToggle?.getAttribute('aria-expanded')).toBe('false');
		expect(host.textContent).not.toContain('Historical Worker');

		app.unmount();
		host.remove();
	});
});
