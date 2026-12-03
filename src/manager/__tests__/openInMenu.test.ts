/**
 * @jest-environment jsdom
 */
import { invoke } from '@tauri-apps/api/core';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import {
	closeOpenInMenu,
	openApps,
	showOpenInMenu,
	type OpenApps,
} from '../openInApp';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const mockInvoke = invoke as jest.MockedFunction<typeof invoke>;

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

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	return require(id);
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

const makeI18n = () =>
	createI18n({
		legacy: true,
		locale: 'en',
		fallbackLocale: 'en',
		missingWarn: false,
		fallbackWarn: false,
		messages: { en: { manager: enManager }, ru: { manager: ruManager } },
	});

const APPS: OpenApps = {
	supported: true,
	browsers: [
		{ id: 'chrome', label: 'Google Chrome' },
		{ id: 'safari', label: 'Safari' },
	],
	editors: [
		{ id: 'vscode', label: 'VS Code' },
		{ id: 'cursor', label: 'Cursor' },
	],
	finder: true,
};

const flush = async () => {
	await nextTick();
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

const mountMenu = () => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load('OpenInMenu')) }).use(
		makeI18n(),
	);
	app.mount(el);
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const itemByText = (text: string): HTMLButtonElement => {
	const found = Array.from(
		document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
	).find((b) => b.textContent?.trim() === text);
	if (!found) throw new Error(`no menu item ${text}`);
	return found;
};

describe('OpenInMenu', () => {
	let mounted: ReturnType<typeof mountMenu> | null = null;
	let anchor: HTMLButtonElement;

	beforeEach(() => {
		mockInvoke.mockReset();
		mockInvoke.mockResolvedValue(undefined);
		openApps.value = APPS;
		document.body.innerHTML = '';
		anchor = document.createElement('button');
		anchor.className = 'open-in-btn';
		document.body.appendChild(anchor);
		mounted = mountMenu();
	});

	afterEach(() => {
		closeOpenInMenu();
		mounted?.unmount();
		mounted = null;
	});

	it('runs the Open in editor item with exact args', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		itemByText('Open in Cursor').click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('manager_open_path', {
			path: '/a/b/c.ts',
			action: 'open_in',
			appId: 'cursor',
			scope: 'item',
		});
		expect(document.querySelector('[role="menu"]')).toBeNull();
	});

	it('runs the folder-in-editor item with scope folder', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		itemByText('Open folder in VS Code').click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('manager_open_path', {
			path: '/a/b/c.ts',
			action: 'open_in',
			appId: 'vscode',
			scope: 'folder',
		});
	});

	it('runs reveal and default-app items without app or scope keys', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		itemByText('Show in Finder').click();
		await flush();
		expect(mockInvoke).toHaveBeenLastCalledWith('manager_open_path', {
			path: '/a/b/c.ts',
			action: 'reveal',
		});

		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		itemByText('Open in default app').click();
		await flush();
		expect(mockInvoke).toHaveBeenLastCalledWith('manager_open_path', {
			path: '/a/b/c.ts',
			action: 'open_default',
		});
	});

	it('opens a link in the default browser or in a detected browser', async () => {
		showOpenInMenu(anchor, { kind: 'link', value: 'https://tmgr.dev/docs' });
		await flush();
		itemByText('Open in default browser').click();
		await flush();
		expect(mockInvoke).toHaveBeenLastCalledWith('manager_open_external_url', {
			url: 'https://tmgr.dev/docs',
		});

		showOpenInMenu(anchor, { kind: 'link', value: 'https://tmgr.dev/docs' });
		await flush();
		itemByText('Open in Google Chrome').click();
		await flush();
		expect(mockInvoke).toHaveBeenLastCalledWith('manager_open_url_in', {
			url: 'https://tmgr.dev/docs',
			appId: 'chrome',
		});
	});

	it('shows a mapped error inline and keeps the menu open', async () => {
		mockInvoke.mockRejectedValueOnce('app not found');
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		itemByText('Open in Cursor').click();
		await flush();
		const alert = document.querySelector('[role="alert"]');
		expect(alert?.textContent).toBe('App not found');
		expect(document.querySelector('[role="menu"]')).not.toBeNull();
	});

	it('maps known and unknown Rust errors to localized text', async () => {
		const cases: Array<[string, string]> = [
			['only available on macOS', 'Available only on macOS'],
			['could not open', 'Could not open'],
			['invalid path', 'Invalid path'],
			['invalid link', 'Invalid link'],
			[
				'this file cannot be opened in the default app',
				'This file cannot be opened in the default app',
			],
			['weird failure from the backend', 'Could not open'],
		];
		for (const [raw, text] of cases) {
			mockInvoke.mockRejectedValueOnce(raw);
			showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
			await flush();
			itemByText('Open in Cursor').click();
			await flush();
			expect(document.querySelector('[role="alert"]')?.textContent).toBe(text);
			closeOpenInMenu();
			await flush();
		}
	});

	it('hides folder items for a directory-looking path', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/project' });
		await flush();
		expect(() => itemByText('Open folder in VS Code')).toThrow();
		expect(itemByText('Open in VS Code')).toBeTruthy();
		closeOpenInMenu();
		await flush();
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		expect(itemByText('Open folder in VS Code')).toBeTruthy();
	});

	it('closes when the page scrolls or the anchor is detached', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		document.dispatchEvent(new Event('scroll'));
		await flush();
		expect(document.querySelector('[role="menu"]')).toBeNull();

		const gone = document.createElement('button');
		document.body.appendChild(gone);
		showOpenInMenu(gone, { kind: 'path', value: '/a/b/c.ts' });
		gone.remove();
		await flush();
		expect(document.querySelector('[role="menu"]')).toBeNull();
	});

	it('uses aria-disabled while busy so focus stays', async () => {
		let release: () => void = () => undefined;
		mockInvoke.mockImplementationOnce(
			() =>
				new Promise<undefined>((resolve) => {
					release = () => resolve(undefined);
				}),
		);
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		const item = itemByText('Open in Cursor');
		item.focus();
		item.click();
		await flush();
		expect(item.getAttribute('aria-disabled')).toBe('true');
		expect(item.hasAttribute('disabled')).toBe(false);
		expect(document.activeElement).toBe(item);
		release();
		await flush();
	});

	it('closes on Escape and returns focus to the trigger', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		expect(document.activeElement).toBe(itemByText('Show in Finder'));
		window.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
		);
		await flush();
		expect(document.querySelector('[role="menu"]')).toBeNull();
		expect(document.activeElement).toBe(anchor);
	});

	it('moves focus with arrow keys', async () => {
		showOpenInMenu(anchor, { kind: 'path', value: '/a/b/c.ts' });
		await flush();
		const menu = document.querySelector<HTMLElement>('[role="menu"]')!;
		menu.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }),
		);
		expect(document.activeElement).toBe(itemByText('Open in VS Code'));
	});
});
