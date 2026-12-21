/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import type { AuditEntry } from '../types';

const mockInvoke = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	Channel: class {},
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@tauri-apps/api/event', () => ({
	listen: jest.fn(),
}));

import { managerAudit } from '../api';

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const loadAuditTab = (): Component => {
	const filename = join(__dirname, '..', 'components', 'AuditTab.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'AuditTab' });
	const mod = { exports: {} as Record<string, unknown> };
	const localRequire = (id: string): unknown => {
		if (id === './viewHelpers') return require('../components/viewHelpers');
		if (id === '../types') return require('../types');
		return require(id);
	};
	new Function('module', 'exports', 'require', toCjs(script.content))(
		mod,
		mod.exports,
		localRequire,
	);
	const comp = (mod.exports.default ?? mod.exports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'AuditTab',
		compilerOptions: { mode: 'module' },
	});
	const tplMod = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', toCjs(tpl.code))(
		tplMod,
		tplMod.exports,
		localRequire,
	);
	comp.render = tplMod.exports.render;
	return comp;
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

describe('managerAudit API', () => {
	beforeEach(() => {
		mockInvoke.mockReset();
	});

	it('invokes manager_audit and returns entries', async () => {
		const sample: AuditEntry[] = [
			{
				ts_ms: 1700000000000,
				action: 'runner.start',
				detail: 'v0.9.354 · startup',
				needs_approval: false,
				actor: 'daemon',
				source: 'runner',
				outcome: 'ok',
			},
		];
		mockInvoke.mockResolvedValueOnce(sample);
		await expect(managerAudit()).resolves.toEqual(sample);
		expect(mockInvoke).toHaveBeenCalledWith('manager_audit');
	});

	it('returns an empty array when manager_audit command is missing', async () => {
		mockInvoke.mockRejectedValueOnce(
			new Error('unknown command manager_audit'),
		);
		await expect(managerAudit()).resolves.toEqual([]);
	});

	it('rethrows unexpected errors', async () => {
		mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
		await expect(managerAudit()).rejects.toThrow('permission denied');
	});
});

describe('AuditTab component', () => {
	const AuditTab = loadAuditTab();

	const mountTab = async (props: Record<string, unknown>) => {
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () => h(AuditTab, props),
		}).use(i18n);
		app.mount(el);
		await nextTick();
		return {
			el,
			unmount: () => {
				app.unmount();
				el.remove();
			},
		};
	};

	it('renders actor, source, action, detail, outcome and emits refresh on click', async () => {
		const onRefresh = jest.fn();
		const ts = new Date(2026, 10, 21, 9, 15).getTime();
		const { el, unmount } = await mountTab({
			entries: [
				{
					ts_ms: ts,
					action: 'rpc:spawn',
					detail: 'from mx_peer · session s_1',
					needs_approval: true,
					actor: 'mx_peer',
					source: 'rpc',
					outcome: 'refused',
				},
			],
			onRefresh,
		});
		expect(el.textContent).toContain('09:15');
		expect(el.textContent).toContain('rpc:spawn');
		expect(el.textContent).toContain('rpc · mx_peer · refused');
		expect(el.textContent).toContain('from mx_peer · session s_1');
		expect(el.textContent).toContain('needs approval');

		const btn = el.querySelector('button.audit-refresh') as HTMLButtonElement;
		expect(btn).not.toBeNull();
		expect(btn.disabled).toBe(false);
		btn.click();
		await nextTick();
		expect(onRefresh).toHaveBeenCalledTimes(1);
		unmount();
	});

	it('disables the refresh button while loading', async () => {
		const { el, unmount } = await mountTab({
			entries: [],
			loading: true,
		});
		const btn = el.querySelector('button.audit-refresh') as HTMLButtonElement;
		expect(btn.disabled).toBe(true);
		unmount();
	});
});
