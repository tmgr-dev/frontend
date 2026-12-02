/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, type Component } from 'vue';
import type {
	FolderBrowseResult,
	FolderCreateWorktreeResult,
	FolderMkdirResult,
	FolderPinResult,
	FolderProjectsResult,
	FolderWorktreesResult,
} from '../types';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

interface FolderPickerApi {
	projects: (machine: string) => Promise<FolderProjectsResult>;
	browse: (machine: string, dir: string) => Promise<FolderBrowseResult>;
	worktrees: (machine: string, repo?: string) => Promise<FolderWorktreesResult>;
	pin: (machine: string, path: string) => Promise<FolderPinResult>;
	unpin: (machine: string, path: string) => Promise<FolderPinResult>;
	mkdir: (
		machine: string,
		parent: string,
		name: string,
	) => Promise<FolderMkdirResult>;
	createWorktree: (
		machine: string,
		repo: string,
		branch: string,
	) => Promise<FolderCreateWorktreeResult>;
}

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const mod = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		mod,
		mod.exports,
		requireFn,
	);
	return mod.exports;
};

function loadFolderPicker(): Component {
	const filename = join(__dirname, '..', 'components', 'FolderPicker.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'FolderPicker' });
	const localRequire = (id: string): unknown => {
		if (id === '../api') return require('../api');
		if (id === 'vue') return require('vue');
		return require(id);
	};
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'FolderPicker',
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	return comp;
}

const FolderPicker = loadFolderPicker();

function flush(): Promise<void> {
	return new Promise((r) => setTimeout(r, 0));
}

function mountPicker(props: Record<string, unknown>) {
	const host = document.createElement('div');
	document.body.appendChild(host);
	let latest = String(props.modelValue ?? '');
	const app = createApp(FolderPicker, {
		...props,
		'onUpdate:modelValue': (v: string) => {
			latest = v;
		},
	});
	app.config.globalProperties.$t = ((
		key: string,
		params?: Record<string, unknown>,
	) => {
		if (!params) return key;
		return `${key}:${JSON.stringify(params)}`;
	}) as typeof app.config.globalProperties.$t;
	app.mount(host);
	return {
		host,
		get value() {
			return latest;
		},
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
}

function makeFakeApi(): FolderPickerApi {
	const pins = ['/repo/tmgr'];
	return {
		projects: jest.fn(async () => ({
			home: '/home/u',
			pins: [...pins],
			projects: [
				{
					path: '/repo/tmgr',
					name: 'tmgr',
					pinned: true,
					live: 2,
					last_ms: 1000,
					branch: 'master',
					dirty: false,
					has_children: true,
				},
				{
					path: '/repo/other',
					name: 'other',
					pinned: false,
					live: 0,
					last_ms: 500,
					branch: 'main',
					dirty: true,
					has_children: false,
				},
			],
		})),
		browse: jest.fn(async (_machine, dir) => ({
			dir,
			parent: dir === '/' ? null : '/repo',
			exists: true,
			entries: [
				{
					name: 'src',
					path: `${dir}/src`,
					has_children: true,
					is_git: false,
					live: 0,
					pinned: false,
				},
			],
		})),
		worktrees: jest.fn(async () => ({
			worktrees: [
				{
					path: '/repo/tmgr-worktrees/feat-a',
					name: 'feat-a',
					parent: 'tmgr',
					parent_path: '/repo/tmgr',
					branch: 'feat/a',
					dirty: false,
					live: 1,
					pinned: false,
				},
			],
		})),
		pin: jest.fn(async (_m, p) => {
			if (!pins.includes(p)) pins.unshift(p);
			return { pins: [...pins] };
		}),
		unpin: jest.fn(async (_m, p) => {
			const i = pins.indexOf(p);
			if (i >= 0) pins.splice(i, 1);
			return { pins: [...pins] };
		}),
		mkdir: jest.fn(async (_m, parent, name) => ({
			path: `${parent}/${name}`,
			name,
			created: true,
		})),
		createWorktree: jest.fn(async (_m, repo, branch) => ({
			worktree: {
				path: `${repo}-worktrees/${branch.replace(/\//g, '-')}`,
				name: branch.replace(/\//g, '-'),
				parent: 'tmgr',
				parent_path: repo,
				branch,
				dirty: false,
				live: 0,
				pinned: false,
			},
		})),
	};
}

describe('FolderPicker.vue', () => {
	it('renders projects with pinned section, live badge, git branch, and switches tabs', async () => {
		const api = makeFakeApi();
		const m = mountPicker({
			machine: 'mx_local',
			machineLabel: 'MacBook',
			isRemote: false,
			supportsFolders: true,
			modelValue: '',
			api,
		});
		await flush();
		await nextTick();

		expect(api.projects).toHaveBeenCalledWith('mx_local');
		expect(m.host.textContent).toContain('tmgr');
		expect(m.host.textContent).toContain('master');
		expect(m.host.textContent).toContain('other');
		expect(m.value).toBe('/repo/tmgr');

		const tabs = m.host.querySelectorAll<HTMLButtonElement>('[role="tab"]');
		tabs[1].click();
		await flush();
		await nextTick();
		expect(api.browse).toHaveBeenCalled();
		expect(m.host.textContent).toContain('src');

		tabs[2].click();
		await flush();
		await nextTick();
		expect(m.host.textContent).toContain('feat-a');
		expect(m.host.textContent).toContain('wt · tmgr');

		m.unmount();
	});

	it('falls back to raw path input when remote machine does not support folders', async () => {
		const api = makeFakeApi();
		const m = mountPicker({
			machine: 'mx_old',
			machineLabel: 'Old Studio',
			isRemote: true,
			supportsFolders: false,
			modelValue: '/data/app',
			api,
		});
		await flush();
		await nextTick();

		expect(api.projects).not.toHaveBeenCalled();
		const input = m.host.querySelector<HTMLInputElement>('#mgr-new-folder');
		expect(input).not.toBeNull();
		expect(input?.value).toBe('/data/app');
		expect(m.host.textContent).toContain(
			'manager.folderPicker.unsupportedHint',
		);

		m.unmount();
	});

	it('toggles pin and creates worktree via inline bar', async () => {
		const api = makeFakeApi();
		const m = mountPicker({
			machine: 'mx_local',
			isRemote: false,
			supportsFolders: true,
			modelValue: '/repo/tmgr',
			api,
		});
		await flush();
		await nextTick();

		const stars = m.host.querySelectorAll<HTMLButtonElement>('.fp-star');
		stars[1].click();
		await flush();
		await nextTick();
		expect(api.pin).toHaveBeenCalledWith('mx_local', '/repo/other');

		const miniBtns = m.host.querySelectorAll<HTMLButtonElement>('.fp-mini-btn');
		miniBtns[1].click();
		await nextTick();
		const createInput =
			m.host.querySelector<HTMLInputElement>('.fp-create-input');
		expect(createInput).not.toBeNull();
		if (createInput) {
			createInput.value = 'feat/new-wt';
			createInput.dispatchEvent(new Event('input'));
		}
		await nextTick();
		m.host.querySelector<HTMLButtonElement>('.fp-mini-ok')?.click();
		await flush();
		await nextTick();

		expect(api.createWorktree).toHaveBeenCalledWith(
			'mx_local',
			'/repo/tmgr',
			'feat/new-wt',
		);
		expect(m.value).toBe('/repo/tmgr-worktrees/feat-new-wt');

		m.unmount();
	});
});
