import { i18n, setLocale } from '@/i18n';
import { DEFAULT_SHORTCUTS, shortcutConfig } from '@/utils/desktopShortcuts';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';

const mockInvoke = jest.fn();
let mockIsDesktop = true;

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@/utils/desktop', () => {
	const actual = jest.requireActual('@/utils/desktop');
	return {
		...actual,
		isDesktopApp: () => mockIsDesktop,
		desktopPlatform: () => 'macos',
	};
});

jest.mock('lucide-vue-next', () => {
	const { h } = jest.requireActual('vue');
	return {
		BotMessageSquare: {
			render(this: any) {
				return h('svg', { ...this.$attrs, 'data-icon': 'bot-message-square' });
			},
		},
	};
});

const loadComponent = () => {
	const filename = join(__dirname, '../ManagerChatButton.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'manager-chat-button' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'manager-chat-button',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpile = (code: string) =>
		ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			require,
			module,
			module.exports,
		);
		return module.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const mountButton = () => {
	const component = loadComponent();
	const state = component.setup({}, {});
	const render = () =>
		renderToString(
			createSSRApp({ ...component, setup: () => state }).use(i18n),
		);
	return { state, render };
};

beforeEach(async () => {
	mockIsDesktop = true;
	mockInvoke.mockReset();
	mockInvoke.mockResolvedValue(undefined);
	shortcutConfig.value = {
		...DEFAULT_SHORTCUTS,
		manager: { ...DEFAULT_SHORTCUTS.manager },
	};
	await setLocale('en', { persist: false });
});

test('renders in Desktop Tauri runtime with label, shortcut tooltip, and dark mode styles', async () => {
	const { render } = mountButton();
	const html = await render();

	expect(html).toContain('data-testid="manager-chat-button"');
	expect(html).toContain('data-icon="bot-message-square"');
	expect(html).toContain('Manager');
	expect(html).toContain('title="Open Manager Chat (⌥⇧M)"');
	expect(html).toContain('aria-label="Open Manager Chat (⌥⇧M)"');
	expect(html).toContain('dark:bg-sidebar-primary/15');
});

test('hides in plain Web runtime', async () => {
	mockIsDesktop = false;
	const { render } = mountButton();
	const html = await render();

	expect(html).not.toContain('manager-chat-button');
	expect(html).not.toContain('<button');
});

test('omits shortcut from tooltip when manager shortcut is disabled', async () => {
	shortcutConfig.value = {
		...DEFAULT_SHORTCUTS,
		manager: { accelerator: 'Alt+Shift+M', enabled: false },
	};
	const { render } = mountButton();
	const html = await render();

	expect(html).toContain('title="Open Manager Chat"');
	expect(html).not.toContain('⌥⇧M');
});

test('renders Russian copy when locale is ru', async () => {
	await setLocale('ru', { persist: false });
	const { render } = mountButton();
	const html = await render();

	expect(html).toContain('Менеджер');
	expect(html).toContain('title="Открыть Менеджер Чат (⌥⇧M)"');
});

test('clicking invokes hotkey_open with manager target', async () => {
	const { state } = mountButton();

	await state.openManagerChat();

	expect(mockInvoke).toHaveBeenCalledTimes(1);
	expect(mockInvoke).toHaveBeenCalledWith('hotkey_open', { target: 'manager' });
});

test('handles invoke errors cleanly without unhandled rejection', async () => {
	const errorSpy = jest.spyOn(console, 'error').mockImplementation(() => {});
	const boom = new Error('window open failed');
	mockInvoke.mockRejectedValueOnce(boom);
	const { state } = mountButton();

	await expect(state.openManagerChat()).resolves.toBeUndefined();

	expect(errorSpy).toHaveBeenCalledWith('Could not open Manager Chat', boom);
	errorSpy.mockRestore();
});

test('does not invoke Tauri command when not in Desktop runtime', async () => {
	mockIsDesktop = false;
	const { state } = mountButton();

	await state.openManagerChat();

	expect(mockInvoke).not.toHaveBeenCalled();
});
