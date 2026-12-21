/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, type Component } from 'vue';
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
});
