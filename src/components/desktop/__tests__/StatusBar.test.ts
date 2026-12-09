/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, ref } from 'vue';

let mockIsDesktop = true;
const mockGetVersion = jest.fn();
const mockCheckForUpdateManually = jest.fn();
const mockInstallUpdate = jest.fn();
const mockOpenWhatsNew = jest.fn();
const mockUpdateState = ref({ status: 'idle', version: '' });

jest.mock('@/utils/desktop', () => ({
	isDesktopApp: () => mockIsDesktop,
}));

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

jest.mock('@/components/desktop/ActiveTimers.vue', () => {
	const { h } = jest.requireActual('vue');
	return {
		__esModule: true,
		default: {
			props: ['tasks', 'side'],
			render(this: any) {
				return h('div', {
					'data-testid': 'timers-stub',
					'data-side': this.side,
					'data-count': this.tasks.length,
				});
			},
		},
	};
});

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
	return {
		DropdownMenu: passthrough,
		DropdownMenuContent: passthrough,
		DropdownMenuItem: passthrough,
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
		Bell: icon('bell'),
		BellOff: icon('bell-off'),
		Check: icon('check'),
		ChevronRight: icon('chevron-right'),
		Download: icon('download'),
		RefreshCw: icon('refresh-cw'),
		Sparkles: icon('sparkles'),
	};
});

const loadStatusBar = () => {
	const filename = join(__dirname, '../StatusBar.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'status-bar' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'status-bar',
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

const mountStatusBar = async (tasks: unknown[] = []) => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	const component = loadStatusBar();
	const app = createApp(component, { tasks }).use(i18n);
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
	mockIsDesktop = true;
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

test('renders refresh update button next to version in Desktop and hides it in Web', async () => {
	const desktop = await mountStatusBar();
	const btn = desktop.container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement | null;
	expect(desktop.container.textContent).toContain('v0.9.242');
	expect(btn).not.toBeNull();
	expect(btn?.disabled).toBe(false);
	expect(btn?.getAttribute('aria-label')).toBe('Check for updates');
	expect(btn?.getAttribute('title')).toBe('Check for updates');
	expect(btn?.querySelector('[data-icon="refresh-cw"]')).not.toBeNull();
	desktop.unmount();

	mockIsDesktop = false;
	const web = await mountStatusBar();
	expect(
		web.container.querySelector('[data-testid="statusbar-check-updates"]'),
	).toBeNull();
	web.unmount();
});

test('spins and disables during in-flight check and dedupes concurrent clicks', async () => {
	const pending = deferred();
	mockCheckForUpdateManually.mockImplementation(() => {
		mockUpdateState.value = { status: 'checking', version: '' };
		return pending.promise;
	});

	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

	btn.click();
	await nextTick();

	expect(mockCheckForUpdateManually).toHaveBeenCalledTimes(1);
	expect(btn.disabled).toBe(true);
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
	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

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

	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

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

	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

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

	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

	btn.click();
	await flushPromises();

	expect(btn.querySelector('[data-icon="alert-circle"]')).not.toBeNull();
	expect(btn.getAttribute('title')).toBe('Update check failed');
	unmount();
});

test('marks refresh button busy, disabled, and spinning while update is installing', async () => {
	mockUpdateState.value = { status: 'installing', version: '0.9.243' };

	const { container, unmount } = await mountStatusBar();
	const btn = container.querySelector(
		'[data-testid="statusbar-check-updates"]',
	) as HTMLButtonElement;

	expect(btn.disabled).toBe(true);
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

test('status bar passes every active task to the timers opening upward', async () => {
	const bar = await mountStatusBar([{ id: 1 }, { id: 2 }]);
	const stub = bar.container.querySelector('[data-testid="timers-stub"]')!;
	expect(stub.getAttribute('data-count')).toBe('2');
	expect(stub.getAttribute('data-side')).toBe('top');
	bar.unmount();
});
