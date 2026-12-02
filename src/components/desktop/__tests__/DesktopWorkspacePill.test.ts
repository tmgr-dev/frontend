import { i18n, setLocale } from '@/i18n';
import { DesktopPlatform } from '@/utils/desktop';
import { DEFAULT_SHORTCUTS, shortcutConfig } from '@/utils/desktopShortcuts';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';

const mockInvoke = jest.fn();
const mockListen = jest.fn();
let mockIsDesktop = true;
let mockPlatform: DesktopPlatform | null = 'macos';

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@tauri-apps/api/event', () => ({
	listen: (...args: unknown[]) => mockListen(...args),
}));

jest.mock('@/utils/desktop', () => {
	const actual = jest.requireActual('@/utils/desktop');
	return {
		...actual,
		isDesktopApp: () => mockIsDesktop,
		desktopPlatform: () => mockPlatform,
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
		Send: {
			render(this: any) {
				return h('svg', { ...this.$attrs, 'data-icon': 'send' });
			},
		},
		Zap: {
			render(this: any) {
				return h('svg', { ...this.$attrs, 'data-icon': 'zap' });
			},
		},
	};
});

const loadComponent = () => {
	const filename = join(__dirname, '../DesktopWorkspacePill.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'desktop-workspace-pill' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'desktop-workspace-pill',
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

const mountPill = () => {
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
	mockPlatform = 'macos';
	mockInvoke.mockReset();
	mockInvoke.mockResolvedValue(0);
	mockListen.mockReset();
	mockListen.mockResolvedValue(jest.fn());
	shortcutConfig.value = {
		...DEFAULT_SHORTCUTS,
		manager: { ...DEFAULT_SHORTCUTS.manager },
		decisions: { ...DEFAULT_SHORTCUTS.decisions },
	};
	await setLocale('en', { persist: false });
});

test('renders Variant B inset tab-tray with Manager and Decisions in Desktop runtime', async () => {
	const { render } = mountPill();
	const html = await render();

	expect(html).toContain('data-testid="desktop-workspace-pill"');
	expect(html).toContain('role="group"');
	expect(html).toContain('aria-label="Agent workspace"');
	expect(html).toContain('data-testid="desktop-pill-manager"');
	expect(html).toContain('data-icon="bot-message-square"');
	expect(html).toContain('Manager');
	expect(html).toContain('title="Open Manager Chat (⌥⇧M)"');
	expect(html).toContain('aria-label="Open Manager Chat (⌥⇧M)"');
	expect(html).toContain('data-testid="desktop-pill-decisions"');
	expect(html).toContain('data-icon="zap"');
	expect(html).toContain('Decisions');
	expect(html).toContain('title="Open Decisions (⌥⇧D)"');
	expect(html).toContain('aria-label="Open Decisions (⌥⇧D)"');
	expect(html).not.toContain('data-testid="desktop-pill-decisions-badge"');
	expect(html).not.toContain('text-amber-600');
});

test('hides completely in plain Web runtime', async () => {
	mockIsDesktop = false;
	const { render } = mountPill();
	const html = await render();

	expect(html).not.toContain('desktop-workspace-pill');
	expect(html).not.toContain('<button');
});

const flush = () => new Promise((resolve) => setImmediate(resolve));

test('hides Decisions button on Windows where Decisions is unavailable', async () => {
	mockPlatform = 'windows';
	const { state, render } = mountPill();
	await state.startDecisionsSync();
	const html = await render();

	expect(html).toContain('data-testid="desktop-pill-manager"');
	expect(html).not.toContain('data-testid="desktop-pill-decisions"');
	expect(mockListen).not.toHaveBeenCalled();
	expect(mockInvoke).not.toHaveBeenCalled();

	await state.openDecisions();
	expect(mockInvoke).not.toHaveBeenCalled();
});

test('hides Decisions button and blocks sync/clicks when desktopPlatform() is null', async () => {
	mockPlatform = null;
	const { state, render } = mountPill();
	await state.startDecisionsSync();
	const html = await render();

	expect(html).toContain('data-testid="desktop-pill-manager"');
	expect(html).not.toContain('data-testid="desktop-pill-decisions"');
	expect(mockListen).not.toHaveBeenCalled();
	expect(mockInvoke).not.toHaveBeenCalled();

	await state.openDecisions();
	expect(mockInvoke).not.toHaveBeenCalled();
});

test('shows Decisions button on Linux desktop runtime', async () => {
	mockPlatform = 'linux';
	const { render } = mountPill();
	const html = await render();

	expect(html).toContain('data-testid="desktop-pill-decisions"');
});

test('omits shortcuts from tooltips when shortcuts are disabled', async () => {
	shortcutConfig.value = {
		...DEFAULT_SHORTCUTS,
		manager: { accelerator: 'Alt+Shift+M', enabled: false },
		decisions: { accelerator: 'Alt+Shift+D', enabled: false },
	};
	const { render } = mountPill();
	const html = await render();

	expect(html).toContain('title="Open Manager Chat"');
	expect(html).toContain('title="Open Decisions"');
	expect(html).not.toContain('⌥⇧M');
	expect(html).not.toContain('⌥⇧D');
});

test('renders Russian copy when locale is ru', async () => {
	await setLocale('ru', { persist: false });
	const { render } = mountPill();
	const html = await render();

	expect(html).toContain('aria-label="Пространство агентов"');
	expect(html).toContain('Менеджер');
	expect(html).toContain('title="Открыть Менеджер Чат (⌥⇧M)"');
	expect(html).toContain('Решения');
	expect(html).toContain('title="Открыть Решения (⌥⇧D)"');
});

test('clicking Manager invokes hotkey_open with manager target', async () => {
	const { state } = mountPill();

	await state.openManagerChat();

	expect(mockInvoke).toHaveBeenCalledTimes(1);
	expect(mockInvoke).toHaveBeenCalledWith('hotkey_open', { target: 'manager' });
});

test('clicking Decisions invokes hotkey_open with decisions target', async () => {
	const { state } = mountPill();

	await state.openDecisions();

	expect(mockInvoke).toHaveBeenCalledTimes(1);
	expect(mockInvoke).toHaveBeenCalledWith('hotkey_open', {
		target: 'decisions',
	});
});

test('loads initial pending Decisions count and shows amber badge when > 0', async () => {
	mockInvoke.mockResolvedValueOnce(2);
	const { state, render } = mountPill();

	await state.startDecisionsSync();
	const html = await render();

	expect(mockInvoke).toHaveBeenCalledWith('decisions_open_count');
	expect(state.pendingDecisions.value).toBe(2);
	expect(html).toContain('data-testid="desktop-pill-decisions-badge"');
	expect(html).toContain('>2</span>');
	expect(html).toContain('text-amber-600');
});

test('updates badge live on decisions://changed events and hides badge when count returns to 0', async () => {
	let listener: ((event: { payload: { count?: unknown } }) => void) | null =
		null;
	mockListen.mockImplementationOnce(async (_event, cb) => {
		listener = cb;
		return jest.fn();
	});
	mockInvoke.mockResolvedValueOnce(0);

	const { state, render } = mountPill();
	await state.startDecisionsSync();

	expect(await render()).not.toContain('desktop-pill-decisions-badge');

	listener!({ payload: { count: 4 } });
	let html = await render();
	expect(state.pendingDecisions.value).toBe(4);
	expect(html).toContain('desktop-pill-decisions-badge');
	expect(html).toContain('>4</span>');
	expect(html).toContain('text-amber-600');

	listener!({ payload: { count: 0 } });
	html = await render();
	expect(state.pendingDecisions.value).toBe(0);
	expect(html).not.toContain('desktop-pill-decisions-badge');
	expect(html).not.toContain('text-amber-600');

	listener!({ payload: { count: -5 } });
	expect(state.pendingDecisions.value).toBe(0);

	listener!({ payload: { count: Number.NaN } });
	expect(state.pendingDecisions.value).toBe(0);
});

test('live decisions://changed event is not overwritten by slower initial count fetch', async () => {
	let listener: ((event: { payload: { count?: unknown } }) => void) | null =
		null;
	let resolveInitialCount!: (n: number) => void;

	mockListen.mockImplementationOnce(async (_event, cb) => {
		listener = cb;
		return jest.fn();
	});
	mockInvoke.mockImplementationOnce(
		() =>
			new Promise<number>((resolve) => {
				resolveInitialCount = resolve;
			}),
	);

	const { state } = mountPill();
	const syncPromise = state.startDecisionsSync();

	await flush();
	listener!({ payload: { count: 3 } });

	resolveInitialCount(0);
	await syncPromise;

	expect(state.pendingDecisions.value).toBe(3);
});

test('handles invoke errors cleanly without unhandled rejection', async () => {
	const errorSpy = jest.spyOn(console, 'error').mockImplementation(() => {});
	const boom = new Error('window open failed');
	mockInvoke.mockRejectedValueOnce(boom);
	mockInvoke.mockRejectedValueOnce(boom);
	mockInvoke.mockRejectedValueOnce(new Error('count unavailable'));
	const { state } = mountPill();

	await expect(state.openManagerChat()).resolves.toBeUndefined();
	expect(errorSpy).toHaveBeenCalledWith('Could not open Manager Chat', boom);

	await expect(state.openDecisions()).resolves.toBeUndefined();
	expect(errorSpy).toHaveBeenCalledWith('Could not open Decisions', boom);

	await expect(state.startDecisionsSync()).resolves.toBeUndefined();
	expect(state.pendingDecisions.value).toBe(0);

	errorSpy.mockRestore();
});

test('cleans up decisions://changed listener on unmount', async () => {
	const unlisten = jest.fn();
	mockListen.mockResolvedValueOnce(unlisten);
	const { state } = mountPill();

	await state.startDecisionsSync();
	state.stopDecisionsSync();

	expect(unlisten).toHaveBeenCalledTimes(1);
});

test('unsubscribes immediately if unmounted while listen() is still pending', async () => {
	const unlisten = jest.fn();
	let resolveListen!: (fn: () => void) => void;
	mockListen.mockImplementationOnce(
		() =>
			new Promise<() => void>((resolve) => {
				resolveListen = resolve;
			}),
	);

	const { state } = mountPill();
	const syncPromise = state.startDecisionsSync();
	await flush();
	state.stopDecisionsSync();

	resolveListen(unlisten);
	await syncPromise;

	expect(unlisten).toHaveBeenCalledTimes(1);
	expect(mockInvoke).not.toHaveBeenCalled();
});

test('does not invoke Tauri commands when not in Desktop runtime', async () => {
	mockIsDesktop = false;
	const { state } = mountPill();

	await state.startDecisionsSync();
	await state.startOutboxSync();
	await state.openManagerChat();
	await state.openDecisions();
	await state.openOutbox();

	expect(mockListen).not.toHaveBeenCalled();
	expect(mockInvoke).not.toHaveBeenCalled();
});

test('renders Outbox tab with live pending badge and opens outbox on click', async () => {
	mockInvoke.mockResolvedValueOnce(4).mockResolvedValueOnce(7);
	let capturedHandler: (() => void) | undefined;
	mockListen.mockImplementationOnce(async (_event, cb) => {
		capturedHandler = cb;
		return jest.fn();
	});

	const { state, render } = mountPill();
	await state.startOutboxSync();

	expect(mockListen).toHaveBeenCalledWith(
		'outbox://changed',
		expect.any(Function),
	);
	expect(mockInvoke).toHaveBeenCalledWith('outbox_pending_count');
	expect(state.pendingOutbox.value).toBe(4);

	let html = await render();
	expect(html).toContain('data-testid="desktop-pill-outbox"');
	expect(html).toContain('data-testid="desktop-pill-outbox-badge"');
	expect(html).toContain('>4<');

	capturedHandler?.();
	await flush();
	html = await render();
	expect(html).toContain('>7<');

	await state.openOutbox();
	expect(mockInvoke).toHaveBeenCalledWith('hotkey_open', {
		target: 'outbox',
	});
});
