/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, ref } from 'vue';

const mockGetVersion = jest.fn();
const mockCheckForUpdateManually = jest.fn();
const mockInstallUpdate = jest.fn();
const mockOpenWhatsNew = jest.fn();
const mockUpdateState = ref<{
	status: 'idle' | 'checking' | 'ready' | 'installing';
	version: string;
}>({ status: 'idle', version: '' });

jest.mock('@tauri-apps/api/app', () => ({
	getVersion: () => mockGetVersion(),
}));

jest.mock('@/utils/desktopUpdater', () => ({
	updateState: mockUpdateState,
	checkForUpdateManually: () => mockCheckForUpdateManually(),
	installUpdate: () => mockInstallUpdate(),
}));

jest.mock('@/utils/whatsNewState', () => ({
	openWhatsNew: () => mockOpenWhatsNew(),
}));

jest.mock('@/composable/usePusher', () => ({
	usePusher: () => ({ connectionState: ref('connected') }),
}));

jest.mock('@/pluginSystem/state', () => ({
	pluginHost: () => null,
	pluginState: { statusBar: {} },
}));

jest.mock('@/router', () => ({
	__esModule: true,
	default: {},
}));

jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		state: { metaTitle: '', aiPanelOpen: false },
		getters: {
			isLocalOnly: false,
			currentWorkspace: null,
			'featureToggles/isFeatureEnabled': () => false,
		},
		commit: jest.fn(),
	},
}));

jest.mock('@/utils/dnd', () => ({
	dndClock: { now: 0 },
	dndState: { option: 'off' },
	isDndActive: () => false,
	setDnd: jest.fn(),
}));

jest.mock('@/utils/openTaskInWorkspace', () => ({
	openTaskPreferringWindow: jest.fn(),
}));

jest.mock('@/components/cursor/ActiveCursorAgents.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));

jest.mock('@/components/ui/dropdown-menu', () => {
	const { h } = jest.requireActual('vue');
	const passthrough = {
		render(this: any) {
			return h('div', null, this.$slots.default?.());
		},
	};
	const item = {
		emits: ['select'],
		render(this: any) {
			return h(
				'div',
				{
					onClick: () =>
						this.$emit('select', { preventDefault: () => undefined }),
				},
				this.$slots.default?.(),
			);
		},
	};
	return {
		DropdownMenu: passthrough,
		DropdownMenuContent: passthrough,
		DropdownMenuItem: item,
		DropdownMenuTrigger: passthrough,
	};
});

jest.mock('lucide-vue-next', () => {
	const { h } = jest.requireActual('vue');
	const icon = (name: string) => ({
		render(this: any) {
			return h('svg', { ...this.$attrs, 'data-icon': name });
		},
	});
	return {
		AlertCircle: icon('alert-circle'),
		BellOff: icon('bell-off'),
		Check: icon('check'),
		Download: icon('download'),
		RefreshCw: icon('refresh-cw'),
		Sparkles: icon('sparkles'),
	};
});

const loadTitlebarStatus = () => {
	const filename = join(__dirname, '../TitlebarStatus.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'titlebar-status' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'titlebar-status',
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
		const mod = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			require,
			mod,
			mod.exports,
		);
		return mod.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const flushPromises = async () => {
	await Promise.resolve();
	await Promise.resolve();
	await nextTick();
};

const mountTitlebarStatus = async () => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	const component = loadTitlebarStatus();
	const app = createApp(component).use(i18n);
	app.config.globalProperties.$store = {
		getters: { isLocalOnly: false },
		state: { metaTitle: '' },
	} as any;
	app.mount(container);
	await flushPromises();
	return {
		container,
		unmount: () => {
			app.unmount();
			container.remove();
		},
	};
};

const deferred = <T>() => {
	let resolve!: (value: T) => void;
	let reject!: (reason?: unknown) => void;
	const promise = new Promise<T>((res, rej) => {
		resolve = res;
		reject = rej;
	});
	return { promise, resolve, reject };
};

beforeEach(async () => {
	jest.useFakeTimers();
	mockGetVersion.mockReset();
	mockGetVersion.mockResolvedValue('0.9.242');
	mockCheckForUpdateManually.mockReset();
	mockInstallUpdate.mockReset();
	mockOpenWhatsNew.mockReset();
	mockUpdateState.value = { status: 'idle', version: '' };
	await setLocale('en', { persist: false });
});

afterEach(() => {
	jest.useRealTimers();
	document.body.innerHTML = '';
});

test('renders the version and a refresh update item in the connection menu', async () => {
	const desktop = await mountTitlebarStatus();
	const btn = desktop.container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement | null;
	expect(desktop.container.textContent).toContain('v0.9.242');
	expect(btn).not.toBeNull();
	expect(btn?.getAttribute('disabled')).not.toBe('true');
	expect(btn?.getAttribute('aria-label')).toBe('Check for updates');
	expect(btn?.getAttribute('title')).toBe('Check for updates');
	expect(btn?.querySelector('[data-icon="refresh-cw"]')).not.toBeNull();
	desktop.unmount();
});

test("opens What's new from the version item", async () => {
	const { container, unmount } = await mountTitlebarStatus();
	const version = Array.from(container.querySelectorAll('div')).find(
		(el) => el.textContent?.trim() === 'v0.9.242' && el.children.length === 0,
	);
	version?.click();
	expect(mockOpenWhatsNew).toHaveBeenCalledTimes(1);
	unmount();
});

test('spins and disables during in-flight check and dedupes concurrent clicks', async () => {
	const pending = deferred<{ kind: 'up-to-date' }>();
	mockCheckForUpdateManually.mockImplementation(() => {
		mockUpdateState.value = { status: 'checking', version: '' };
		return pending.promise;
	});

	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	btn.click();
	await nextTick();

	expect(mockCheckForUpdateManually).toHaveBeenCalledTimes(1);
	expect(btn.getAttribute('disabled')).toBe('true');
	expect(btn.getAttribute('aria-busy')).toBe('true');
	expect(btn.getAttribute('title')).toBe('Checking for updates…');
	expect(
		btn.querySelector('[data-icon="refresh-cw"]')?.getAttribute('class'),
	).toContain('animate-spin');

	btn.click();
	await nextTick();
	expect(mockCheckForUpdateManually).toHaveBeenCalledTimes(1);

	mockUpdateState.value = { status: 'idle', version: '' };
	pending.resolve({ kind: 'up-to-date' });
	await flushPromises();
	unmount();
});

test('shows temporary up-to-date check icon, resets after 2.5s, and cleans up timer on unmount', async () => {
	mockCheckForUpdateManually.mockResolvedValue({ kind: 'up-to-date' });
	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	btn.click();
	await flushPromises();

	expect(btn.querySelector('[data-icon="check"]')).not.toBeNull();
	expect(btn.getAttribute('aria-label')).toBe('Up to date');
	expect(btn.getAttribute('title')).toBe('Up to date');

	jest.advanceTimersByTime(2500);
	await nextTick();

	expect(btn.querySelector('[data-icon="refresh-cw"]')).not.toBeNull();
	expect(btn.getAttribute('title')).toBe('Check for updates');

	const clearSpy = jest.spyOn(global, 'clearTimeout');
	btn.click();
	await flushPromises();
	unmount();
	expect(clearSpy).toHaveBeenCalled();
	clearSpy.mockRestore();
});

test('hands off to existing update button when an update is available', async () => {
	mockCheckForUpdateManually.mockImplementation(async () => {
		mockUpdateState.value = { status: 'ready', version: '0.9.243' };
		return { kind: 'available', version: '0.9.243' };
	});

	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	btn.click();
	await flushPromises();

	const installBtn = Array.from(container.querySelectorAll('button')).find(
		(el) => el.textContent?.includes('Update to v0.9.243'),
	);
	expect(installBtn).toBeDefined();
	installBtn?.click();
	expect(mockInstallUpdate).toHaveBeenCalledTimes(1);
	expect(btn.querySelector('[data-icon="refresh-cw"]')).not.toBeNull();
	unmount();
});

test('handles error outcome cleanly and resets after 2.5s', async () => {
	mockCheckForUpdateManually.mockResolvedValue({
		kind: 'error',
		message: 'network error',
	});

	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	btn.click();
	await flushPromises();

	expect(btn.querySelector('[data-icon="alert-circle"]')).not.toBeNull();
	expect(btn.getAttribute('aria-label')).toBe('Update check failed');
	expect(btn.getAttribute('title')).toBe('Update check failed');

	jest.advanceTimersByTime(2500);
	await nextTick();

	expect(btn.querySelector('[data-icon="refresh-cw"]')).not.toBeNull();
	expect(btn.getAttribute('title')).toBe('Check for updates');
	unmount();
});

test('handles rejected checkForUpdateManually without unhandled rejection', async () => {
	mockCheckForUpdateManually.mockRejectedValue(new Error('unexpected failure'));

	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	btn.click();
	await flushPromises();

	expect(btn.querySelector('[data-icon="alert-circle"]')).not.toBeNull();
	expect(btn.getAttribute('title')).toBe('Update check failed');
	unmount();
});

test('marks refresh button busy, disabled, and spinning while update is installing', async () => {
	mockUpdateState.value = { status: 'installing', version: '0.9.243' };

	const { container, unmount } = await mountTitlebarStatus();
	const btn = container.querySelector(
		'[data-testid="titlebar-check-updates"]',
	) as HTMLElement;

	expect(btn.getAttribute('disabled')).toBe('true');
	expect(btn.getAttribute('aria-busy')).toBe('true');
	expect(btn.getAttribute('title')).toBe('Updating…');
	expect(
		btn.querySelector('[data-icon="refresh-cw"]')?.getAttribute('class'),
	).toContain('animate-spin');

	btn.click();
	await nextTick();
	expect(mockCheckForUpdateManually).not.toHaveBeenCalled();
	unmount();
});
