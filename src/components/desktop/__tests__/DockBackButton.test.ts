/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick } from 'vue';

let mockDesktop = true;
let mockPlatform: string | null = 'macos';
const mockInvoke = jest.fn();

jest.mock('@/utils/desktop', () => ({
	isDesktopApp: () => mockDesktop,
	desktopPlatform: () => mockPlatform,
}));

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('lucide-vue-next', () => ({
	Undo2: { render: () => null },
}));

const loadComponent = () => {
	const filename = join(__dirname, '../DockBackButton.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'dock-back' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'dock-back',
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

const flush = async () => {
	for (let i = 0; i < 4; i++) await Promise.resolve();
	await nextTick();
};

const mount = async (
	props: Record<string, unknown> = { screen: 'manager' },
) => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	createApp(loadComponent(), props).use(i18n).mount(container);
	await flush();
	return container;
};

beforeEach(async () => {
	mockDesktop = true;
	mockPlatform = 'macos';
	mockInvoke.mockReset();
	mockInvoke.mockResolvedValue(undefined);
	delete (window as any).__TMGR_EMBEDDED__;
	await setLocale('en', { persist: false });
});

afterEach(() => {
	document.body.innerHTML = '';
});

test('renders the labelled button and invokes screen_dock_back with the screen', async () => {
	const container = await mount({ screen: 'outbox' });
	const button = container.querySelector<HTMLButtonElement>(
		'[data-testid="dock-back"]',
	)!;
	expect(button.textContent).toContain('Dock back');
	button.click();
	await flush();
	expect(mockInvoke).toHaveBeenCalledWith('screen_dock_back', {
		screen: 'outbox',
	});
});

test('icon-only mode hides the text but keeps the label', async () => {
	const container = await mount({ screen: 'manager', iconOnly: true });
	const button = container.querySelector('[data-testid="dock-back"]')!;
	expect(button.textContent?.trim()).toBe('');
	expect(button.getAttribute('aria-label')).toBe('Dock back');
});

test.each([
	['web', () => (mockDesktop = false)],
	['windows', () => (mockPlatform = 'windows')],
	['linux', () => (mockPlatform = 'linux')],
	['embedded', () => ((window as any).__TMGR_EMBEDDED__ = true)],
])('is hidden on %s', async (_name, arrange) => {
	arrange();
	const container = await mount();
	expect(container.querySelector('[data-testid="dock-back"]')).toBeNull();
});

test('logs errors and re-enables the button', async () => {
	const error = jest.spyOn(console, 'error').mockImplementation(() => {});
	mockInvoke.mockRejectedValueOnce(new Error('nope'));
	const container = await mount();
	const button = container.querySelector<HTMLButtonElement>(
		'[data-testid="dock-back"]',
	)!;
	button.click();
	await flush();
	expect(error).toHaveBeenCalled();
	expect(button.disabled).toBe(false);
	error.mockRestore();
});
