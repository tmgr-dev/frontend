/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick, ref } from 'vue';
import {
	activeScreen,
	pendingDecisions,
	pendingOutbox,
	terminalTitle,
} from '../rail/activeScreen';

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

let mockMetaTitle = '';
let mockIsLocalOnly = false;
let mockCurrentWorkspace: {
	code: string;
	name: string;
	is_local?: boolean;
	path?: string;
} | null = null;

jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		state: {
			get metaTitle() {
				return mockMetaTitle;
			},
			aiPanelOpen: false,
		},
		getters: {
			get isLocalOnly() {
				return mockIsLocalOnly;
			},
			get currentWorkspace() {
				return mockCurrentWorkspace;
			},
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

const mountStatusBar = async (
	tasks: unknown[] = [],
	extraProps: Record<string, unknown> = {},
) => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	const component = loadStatusBar();
	const app = createApp(component, { tasks, ...extraProps }).use(i18n);
	app.config.globalProperties.$store = {
		getters: { isLocalOnly: mockIsLocalOnly },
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
	mockMetaTitle = '';
	mockIsLocalOnly = false;
	mockCurrentWorkspace = null;
	activeScreen.value = null;
	pendingDecisions.value = 0;
	pendingOutbox.value = 0;
	terminalTitle.value = '';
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

test('status bar does not render active timers; the header shows them', async () => {
	const bar = await mountStatusBar([{ id: 1 }, { id: 2 }]);
	expect(
		bar.container.querySelector('[data-testid^="active-timers"]'),
	).toBeNull();
	bar.unmount();
});

test('supports inFlow prop for Grid layout without fixed bottom positioning', async () => {
	const fixedBar = await mountStatusBar();
	const fixedFooter = fixedBar.container.querySelector(
		'[data-testid="desktop-status-bar"]',
	) as HTMLElement;
	expect(fixedFooter.className).toContain('fixed');
	expect(fixedFooter.className).toContain('bottom-0');
	fixedBar.unmount();

	const flowBar = await mountStatusBar([], { inFlow: true });
	const flowFooter = flowBar.container.querySelector(
		'[data-testid="desktop-status-bar"]',
	) as HTMLElement;
	expect(flowFooter.className).not.toContain('fixed');
	expect(flowFooter.className).toContain('w-full');
	expect(flowFooter.className).toContain('shrink-0');
	expect(flowFooter.className).toContain('border-t');
	expect(flowFooter.className).toContain('h-[var(--statusbar-h)]');
	flowBar.unmount();
});

test('renders subtle emerald Cloud dot or amber Local dot with tooltip', async () => {
	const cloud = await mountStatusBar();
	const cloudDot = cloud.container.querySelector(
		'[data-testid="statusbar-mode-dot"]',
	) as HTMLElement;
	expect(cloudDot).not.toBeNull();
	expect(cloudDot.className).toContain('bg-emerald-500');
	expect(cloudDot.getAttribute('title')).toBe('Cloud');
	cloud.unmount();

	mockCurrentWorkspace = {
		code: 'loc',
		name: 'Local WS',
		is_local: true,
		path: '/tmp/local-ws',
	};
	const local = await mountStatusBar();
	const localDot = local.container.querySelector(
		'[data-testid="statusbar-mode-dot"]',
	) as HTMLElement;
	expect(localDot.className).toContain('bg-amber-500');
	expect(localDot.getAttribute('title')).toBe('Local · /tmp/local-ws');
	local.unmount();
});

test('shows active embedded screen title in breadcrumb instead of underlying route title', async () => {
	mockCurrentWorkspace = { code: 'ws', name: "Owner's workspace" };
	mockMetaTitle = 'Pages';
	activeScreen.value = 'manager';

	const bar = await mountStatusBar();
	expect(bar.container.textContent).toContain('Manager');
	expect(bar.container.textContent).not.toContain('Pages');

	pendingDecisions.value = 2;
	activeScreen.value = 'decisions';
	await nextTick();
	expect(bar.container.textContent).toContain('Decisions (2 pending)');

	pendingOutbox.value = 1;
	activeScreen.value = 'outbox';
	await nextTick();
	expect(bar.container.textContent).toContain('Outbox (1)');

	terminalTitle.value = 'zsh';
	activeScreen.value = 'terminal';
	await nextTick();
	expect(bar.container.textContent).toContain('Terminal · zsh');

	activeScreen.value = null;
	await nextTick();
	expect(bar.container.textContent).toContain('Pages');
	bar.unmount();
});
