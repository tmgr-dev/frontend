/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, ref } from 'vue';
import {
	clampRightDrawerWidth,
	closeRightDrawer,
	installRightDrawerHotkey,
	isRightDrawerHotkey,
	openRightDrawer,
	readQuickNotes,
	resetRightDrawerState,
	RIGHT_DRAWER_DEFAULT_WIDTH,
	RIGHT_DRAWER_MAX_WIDTH,
	RIGHT_DRAWER_MIN_WIDTH,
	RIGHT_DRAWER_WIDTH_STORAGE_KEY,
	rightDrawer,
	rightDrawerShortcutHint,
	setRightDrawerTab,
	setRightDrawerWidth,
	toggleRightDrawer,
	writeQuickNotes,
} from '../rightDrawerState';

let mockIsDesktop = true;
let mockPlatform: 'macos' | 'windows' | 'linux' | null = 'macos';
const mockDecisionsList = jest.fn();
const mockOnDecisionsChanged = jest.fn();
const mockShowScreen = jest.fn();
const mockOpenTimerTask = jest.fn();
const mockStopTaskTimeCounter = jest.fn();
const mockRouterPush = jest.fn();

jest.mock('@/utils/desktop', () => ({
	isDesktopApp: () => mockIsDesktop,
	desktopPlatform: () => mockPlatform,
}));

jest.mock('@/decisions/api', () => ({
	decisionsList: (...args: unknown[]) => mockDecisionsList(...args),
	onDecisionsChanged: (...args: unknown[]) => mockOnDecisionsChanged(...args),
}));

jest.mock('@/components/desktop/rail/screenCommands', () => ({
	showScreen: (...args: unknown[]) => mockShowScreen(...args),
}));

jest.mock('@/utils/openTaskInWorkspace', () => ({
	openTimerTask: (...args: unknown[]) => mockOpenTimerTask(...args),
}));

jest.mock('@/actions/tmgr/tasks', () => ({
	stopTaskTimeCounter: (...args: unknown[]) => mockStopTaskTimeCounter(...args),
}));

jest.mock('@/router', () => ({
	__esModule: true,
	default: {
		push: (...args: unknown[]) => mockRouterPush(...args),
		currentRoute: { value: { name: 'TasksList' } },
	},
}));

jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		commit: jest.fn(),
		state: {},
		getters: {},
	},
}));

jest.mock('lucide-vue-next', () => ({
	ClipboardCheck: { render: () => null },
	ClipboardList: { render: () => null },
	ExternalLink: { render: () => null },
	Square: { render: () => null },
	StickyNote: { render: () => null },
	X: { render: () => null },
}));

const loadDrawer = () => {
	const filename = join(__dirname, '../RightContextDrawer.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'right-context-drawer' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'right-context-drawer',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpile = (code: string) =>
		ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
			fileName: filename,
		}).outputText;
	const resolve = (request: string) =>
		require(request.startsWith('.') ? join(__dirname, '..', request) : request);
	const run = (code: string) => {
		const mod = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			resolve,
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

const flush = async () => {
	for (let i = 0; i < 6; i++) await Promise.resolve();
	await nextTick();
};

const mountDrawer = async (
	initialProps: {
		activeTasks?: Array<Record<string, unknown>>;
		workspaceId?: string | number | null;
		workspaceCode?: string | null;
		workspaceName?: string | null;
	} = {},
) => {
	const Drawer = loadDrawer();
	const container = document.createElement('div');
	document.body.appendChild(container);
	const propsRef = ref({
		activeTasks: initialProps.activeTasks ?? [],
		workspaceId: initialProps.workspaceId ?? 'ws-1',
		workspaceCode: initialProps.workspaceCode ?? 'acme',
		workspaceName: initialProps.workspaceName ?? 'Acme',
	});

	const app = createApp({
		render() {
			return h(Drawer, propsRef.value);
		},
	});
	app.use(i18n).mount(container);
	await flush();
	return {
		container,
		propsRef,
		unmount: () => {
			app.unmount();
			container.remove();
		},
	};
};

beforeEach(async () => {
	localStorage.clear();
	mockIsDesktop = true;
	mockPlatform = 'macos';
	mockDecisionsList.mockReset();
	mockDecisionsList.mockResolvedValue([]);
	mockOnDecisionsChanged.mockReset();
	mockOnDecisionsChanged.mockResolvedValue(() => {});
	mockShowScreen.mockReset();
	mockShowScreen.mockResolvedValue(undefined);
	mockOpenTimerTask.mockReset();
	mockStopTaskTimeCounter.mockReset();
	mockStopTaskTimeCounter.mockResolvedValue(undefined);
	mockRouterPush.mockReset();
	mockRouterPush.mockResolvedValue(undefined);
	resetRightDrawerState();
	await setLocale('en', { persist: false });
	document.body.innerHTML = '';
});

describe('rightDrawerState', () => {
	test('clamps and persists width in localStorage with 380px default', () => {
		expect(rightDrawer.width).toBe(RIGHT_DRAWER_DEFAULT_WIDTH);
		expect(clampRightDrawerWidth(120)).toBe(RIGHT_DRAWER_MIN_WIDTH);
		expect(clampRightDrawerWidth(900)).toBe(RIGHT_DRAWER_MAX_WIDTH);
		expect(clampRightDrawerWidth(Number.NaN)).toBe(RIGHT_DRAWER_DEFAULT_WIDTH);

		setRightDrawerWidth(500);
		expect(rightDrawer.width).toBe(500);
		expect(localStorage.getItem(RIGHT_DRAWER_WIDTH_STORAGE_KEY)).toBe('500');

		localStorage.setItem(RIGHT_DRAWER_WIDTH_STORAGE_KEY, '999');
		resetRightDrawerState();
		expect(rightDrawer.width).toBe(RIGHT_DRAWER_MAX_WIDTH);
	});

	test('toggles, opens, closes, and switches tabs', () => {
		expect(rightDrawer.open).toBe(false);
		toggleRightDrawer();
		expect(rightDrawer.open).toBe(true);

		openRightDrawer('notes');
		expect(rightDrawer.open).toBe(true);
		expect(rightDrawer.activeTab).toBe('notes');

		toggleRightDrawer('notes');
		expect(rightDrawer.open).toBe(false);

		toggleRightDrawer('task');
		expect(rightDrawer.open).toBe(true);
		expect(rightDrawer.activeTab).toBe('task');

		closeRightDrawer();
		expect(rightDrawer.open).toBe(false);
	});

	test('matches Cmd+. on macOS and Ctrl+. elsewhere, ignoring defaultPrevented and cleanup', () => {
		expect(rightDrawerShortcutHint(true)).toBe('⌘.');
		expect(rightDrawerShortcutHint(false)).toBe('Ctrl .');

		expect(
			isRightDrawerHotkey(
				{
					key: '.',
					code: 'Period',
					metaKey: true,
					ctrlKey: false,
					shiftKey: false,
					altKey: false,
					repeat: false,
					defaultPrevented: false,
				},
				true,
			),
		).toBe(true);

		expect(
			isRightDrawerHotkey(
				{
					key: '.',
					code: 'Period',
					metaKey: false,
					ctrlKey: true,
					shiftKey: false,
					altKey: false,
					repeat: false,
					defaultPrevented: false,
				},
				false,
			),
		).toBe(true);

		expect(
			isRightDrawerHotkey(
				{
					key: '.',
					code: 'Period',
					metaKey: true,
					ctrlKey: false,
					shiftKey: false,
					altKey: false,
					repeat: false,
					defaultPrevented: true,
				},
				true,
			),
		).toBe(false);

		const stop = installRightDrawerHotkey(true);
		window.dispatchEvent(
			new KeyboardEvent('keydown', {
				key: '.',
				code: 'Period',
				metaKey: true,
				cancelable: true,
			}),
		);
		expect(rightDrawer.open).toBe(true);

		const prevented = new KeyboardEvent('keydown', {
			key: '.',
			code: 'Period',
			metaKey: true,
			cancelable: true,
		});
		prevented.preventDefault();
		window.dispatchEvent(prevented);
		expect(rightDrawer.open).toBe(true);

		stop();
		window.dispatchEvent(
			new KeyboardEvent('keydown', {
				key: '.',
				code: 'Period',
				metaKey: true,
				cancelable: true,
			}),
		);
		expect(rightDrawer.open).toBe(true);
	});

	test('persists Quick Notes per workspace in localStorage', () => {
		writeQuickNotes('ws-a', 'Alpha note');
		writeQuickNotes('ws-b', 'Beta note');
		expect(readQuickNotes('ws-a')).toBe('Alpha note');
		expect(readQuickNotes('ws-b')).toBe('Beta note');
		writeQuickNotes('ws-a', '');
		expect(readQuickNotes('ws-a')).toBe('');
	});
});

describe('RightContextDrawer component', () => {
	test('renders nothing when closed or outside Desktop', async () => {
		const closed = await mountDrawer();
		expect(
			closed.container.querySelector('[data-testid="right-context-drawer"]'),
		).toBeNull();
		closed.unmount();

		mockIsDesktop = false;
		openRightDrawer('notes');
		const nonDesktop = await mountDrawer();
		expect(
			nonDesktop.container.querySelector(
				'[data-testid="right-context-drawer"]',
			),
		).toBeNull();
		nonDesktop.unmount();
	});

	test('resizes with pointer drag and keyboard arrows, clamps to 300..640px, and closes on Escape / button', async () => {
		openRightDrawer('notes');
		const { container, unmount } = await mountDrawer();

		const drawer = container.querySelector(
			'[data-testid="right-context-drawer"]',
		) as HTMLElement;
		const handle = container.querySelector(
			'[data-testid="right-drawer-resize-handle"]',
		) as HTMLElement;
		expect(drawer.style.width).toBe('380px');

		// Drag left (decreasing clientX) expands right drawer
		handle.dispatchEvent(
			new MouseEvent('pointerdown', { button: 0, clientX: 800, bubbles: true }),
		);
		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 700 }));
		await nextTick();
		expect(drawer.style.width).toBe('480px');

		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 100 }));
		await nextTick();
		expect(drawer.style.width).toBe('640px');

		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 1200 }));
		await nextTick();
		expect(drawer.style.width).toBe('300px');

		window.dispatchEvent(new MouseEvent('pointerup'));
		await nextTick();
		expect(localStorage.getItem(RIGHT_DRAWER_WIDTH_STORAGE_KEY)).toBe('300');

		// Keyboard ArrowLeft expands, ArrowRight narrows, Enter resets
		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft' }));
		await nextTick();
		expect(drawer.style.width).toBe('316px');

		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));
		await nextTick();
		expect(drawer.style.width).toBe('300px');

		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
		await nextTick();
		expect(drawer.style.width).toBe('380px');

		// Escape closes the drawer
		const host = container.querySelector(
			'[data-testid="right-context-drawer-host"]',
		) as HTMLElement;
		host.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		await nextTick();
		expect(rightDrawer.open).toBe(false);
		expect(
			container.querySelector('[data-testid="right-context-drawer"]'),
		).toBeNull();

		// Re-open and close via button
		openRightDrawer('notes');
		await nextTick();
		(
			container.querySelector(
				'[data-testid="right-drawer-close"]',
			) as HTMLButtonElement
		).click();
		await nextTick();
		expect(rightDrawer.open).toBe(false);

		unmount();
	});

	test('switches tabs, loads Decisions, shows active timer tasks, and persists Quick Notes per workspace', async () => {
		mockDecisionsList.mockResolvedValue([
			{
				id: 'card-1',
				state: 'open',
				title: 'Approve release?',
				question: 'Ship v1.2 now?',
				priority: 'high',
				source: { agent: 'release-bot' },
			},
		]);

		openRightDrawer('decisions');
		const { container, propsRef, unmount } = await mountDrawer({
			activeTasks: [
				{
					id: 42,
					title: 'Wire right drawer',
					start_time: Math.floor(Date.now() / 1000) - 65,
					common_time: 120,
					workspace_id: 'ws-1',
				},
			],
			workspaceId: 'ws-1',
			workspaceName: 'Workspace One',
		});

		expect(mockDecisionsList).toHaveBeenCalledTimes(1);
		const decisionCard = container.querySelector(
			'[data-testid="right-drawer-decision-card"]',
		);
		expect(decisionCard?.textContent).toContain('Approve release?');

		// Switch to Task tab
		(
			container.querySelector(
				'[data-testid="right-drawer-tab-task"]',
			) as HTMLButtonElement
		).click();
		await flush();
		expect(rightDrawer.activeTab).toBe('task');
		expect(
			container.querySelector('[data-testid="right-drawer-active-task"]')
				?.textContent,
		).toContain('Wire right drawer');

		// Switch to Quick Notes tab and verify per-workspace persistence
		(
			container.querySelector(
				'[data-testid="right-drawer-tab-notes"]',
			) as HTMLButtonElement
		).click();
		await flush();
		const textarea = container.querySelector(
			'[data-testid="right-drawer-notes-input"]',
		) as HTMLTextAreaElement;
		textarea.value = 'Notes for workspace 1';
		textarea.dispatchEvent(new Event('input'));
		await flush();
		expect(readQuickNotes('ws-1')).toBe('Notes for workspace 1');

		// Switching workspace loads its own notes
		writeQuickNotes('ws-2', 'Notes for workspace 2');
		propsRef.value = {
			...propsRef.value,
			workspaceId: 'ws-2',
			workspaceName: 'Workspace Two',
		};
		await flush();
		expect(
			(
				container.querySelector(
					'[data-testid="right-drawer-notes-input"]',
				) as HTMLTextAreaElement
			).value,
		).toBe('Notes for workspace 2');

		// Clear button clears notes
		(
			container.querySelector(
				'[data-testid="right-drawer-notes-clear"]',
			) as HTMLButtonElement
		).click();
		await flush();
		expect(readQuickNotes('ws-2')).toBe('');

		setRightDrawerTab('decisions');
		unmount();
	});

	test('CustomSidebar.vue wires topbar toggle button, Cmd+. hotkey, and RightContextDrawer', () => {
		const sidebarSrc = readFileSync(
			join(__dirname, '../../general/CustomSidebar.vue'),
			'utf8',
		);
		expect(sidebarSrc).toContain('data-testid="shell-topbar-right-drawer"');
		expect(sidebarSrc).toContain('installRightDrawerHotkey');
		expect(sidebarSrc).toContain('<RightContextDrawer');
	});
});
