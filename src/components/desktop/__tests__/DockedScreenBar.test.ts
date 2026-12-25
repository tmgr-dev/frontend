/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick } from 'vue';
import {
	activeScreen,
	decisionsTabs,
	outboxHeader,
	terminalHeader,
} from '../rail/activeScreen';
import { dockedSuspended } from '../rail/dockedSuspend';

const mockInvoke = jest.fn();
let mockNativeTitleBar = true;

jest.mock('@/utils/desktop', () => ({
	hasNativeTitleBar: () => mockNativeTitleBar,
	isDesktopApp: () => true,
}));

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('lucide-vue-next', () => ({
	ExternalLink: { render: () => null },
	Sparkles: { render: () => null },
	TextCursorInput: { render: () => null },
}));

const run = (code: string, filename: string, require: (id: string) => any) => {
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
			fileName: filename,
		}).outputText,
	)(require, mod, mod.exports);
	return mod.exports;
};

const loadSfc = (file: string): any => {
	const filename = join(__dirname, '..', file);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const id = file.replace(/\W/g, '-');
	const script = compileScript(descriptor, { id });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id,
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const resolve = (request: string) =>
		request.endsWith('.vue')
			? {
					default: [
						'DockedDecisionsTabs',
						'DockedOutboxHeader',
						'DockedTerminalTabs',
					]
						.map((name) => `${name}.vue`)
						.includes(request.replace('./', ''))
						? loadSfc(request.replace('./', ''))
						: { render: () => null },
				}
			: require(
					request.startsWith('.') ? join(__dirname, '..', request) : request,
				);
	return {
		...run(script.content, filename, resolve).default,
		render: run(template.code, filename, require).render,
	};
};

const flush = async () => {
	for (let i = 0; i < 4; i++) await Promise.resolve();
	await nextTick();
};

const mountBar = async () => {
	const container = document.createElement('div');
	document.body.appendChild(container);
	createApp(loadSfc('DockedScreenBar.vue')).use(i18n).mount(container);
	await flush();
	return container;
};

const tabsOf = (container: HTMLElement) =>
	container.querySelector('[data-testid="docked-decisions-tabs"]');

beforeEach(async () => {
	mockInvoke.mockReset();
	mockInvoke.mockResolvedValue(undefined);
	await setLocale('en', { persist: false });
	activeScreen.value = null;
	dockedSuspended.value = false;
	decisionsTabs.value = null;
	outboxHeader.value = null;
	terminalHeader.value = null;
	mockNativeTitleBar = true;
	document.body.innerHTML = '';
});

describe('DockedScreenBar decisions tabs', () => {
	const visible = {
		visible: true,
		tab: 'diff' as const,
		threads: 3,
		checks: 0,
	};

	it('renders the Changes, Checks and Chat tabs for a visible decisions state', async () => {
		activeScreen.value = 'decisions';
		decisionsTabs.value = visible;
		const container = await mountBar();

		const tabs = tabsOf(container);
		expect(tabs).not.toBeNull();
		expect(
			[...tabs!.querySelectorAll('[role="tab"]')].map((el) =>
				el.textContent?.trim(),
			),
		).toEqual(['Changes 3', 'Checks', 'Chat C']);
		expect(
			container
				.querySelector('[data-testid="docked-decisions-tab-diff"]')
				?.getAttribute('aria-selected'),
		).toBe('true');
	});

	it('shows the thread count on Changes and omits the zero checks badge', async () => {
		activeScreen.value = 'decisions';
		decisionsTabs.value = visible;
		const container = await mountBar();

		const changes = container.querySelector(
			'[data-testid="docked-decisions-tab-diff"]',
		);
		const checks = container.querySelector(
			'[data-testid="docked-decisions-tab-checks"]',
		);
		expect(changes?.textContent).toContain('3');
		expect(checks?.querySelector('span')).toBeNull();
	});

	it('places the tabs before the Pop out button', async () => {
		activeScreen.value = 'decisions';
		decisionsTabs.value = visible;
		const container = await mountBar();

		const popOut = container.querySelector(
			'[data-testid="docked-screen-pop-out"]',
		);
		const tabs = tabsOf(container);
		expect(
			tabs!.compareDocumentPosition(popOut!) & Node.DOCUMENT_POSITION_FOLLOWING,
		).toBeTruthy();
	});

	it('does not render the tabs for other screens', async () => {
		activeScreen.value = 'manager';
		decisionsTabs.value = visible;
		const container = await mountBar();

		expect(tabsOf(container)).toBeNull();
	});

	it('does not render the tabs when the state is hidden or missing', async () => {
		activeScreen.value = 'decisions';
		decisionsTabs.value = { ...visible, visible: false };
		const container = await mountBar();
		expect(tabsOf(container)).toBeNull();

		decisionsTabs.value = null;
		await nextTick();
		expect(tabsOf(container)).toBeNull();
	});

	it('invokes decisions_tab_select with the clicked tab action', async () => {
		activeScreen.value = 'decisions';
		decisionsTabs.value = visible;
		const container = await mountBar();

		(
			container.querySelector(
				'[data-testid="docked-decisions-tab-checks"]',
			) as HTMLButtonElement
		).click();
		await flush();

		expect(mockInvoke).toHaveBeenCalledWith('decisions_tab_select', {
			action: 'checks',
		});
	});
});

const byId = (container: HTMLElement, id: string) =>
	container.querySelector(`[data-testid="${id}"]`) as HTMLButtonElement | null;

describe('DockedScreenBar outbox header', () => {
	const state = {
		visible: true,
		done: 2,
		total: 5,
		pending: 3,
		focus: false,
	};

	it('renders progress and the focus toggle before Pop out only on outbox', async () => {
		activeScreen.value = 'outbox';
		outboxHeader.value = state;
		const container = await mountBar();

		expect(byId(container, 'outbox-progress-text')?.textContent).toBe(
			'2 / 5 cleared',
		);
		const focus = byId(container, 'outbox-focus-toggle')!;
		expect(focus.getAttribute('aria-pressed')).toBe('false');
		expect(focus.hasAttribute('data-tauri-drag-region')).toBe(false);
		expect(
			focus.compareDocumentPosition(byId(container, 'docked-screen-pop-out')!) &
				Node.DOCUMENT_POSITION_FOLLOWING,
		).toBeTruthy();

		activeScreen.value = 'terminal';
		await nextTick();
		expect(byId(container, 'outbox-focus-toggle')).toBeNull();
	});

	it('shows All clear when nothing is pending', async () => {
		activeScreen.value = 'outbox';
		outboxHeader.value = { ...state, done: 5, pending: 0, focus: true };
		const container = await mountBar();

		expect(byId(container, 'outbox-progress-text')?.textContent).toBe(
			'All clear!',
		);
		expect(
			byId(container, 'outbox-focus-toggle')?.getAttribute('aria-pressed'),
		).toBe('true');
	});

	it('hides when not visible and invokes outbox_header_action on click', async () => {
		activeScreen.value = 'outbox';
		outboxHeader.value = { ...state, visible: false };
		const container = await mountBar();
		expect(byId(container, 'outbox-focus-toggle')).toBeNull();

		outboxHeader.value = state;
		await nextTick();
		byId(container, 'outbox-focus-toggle')!.click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('outbox_header_action', {
			action: 'focus',
		});
	});
});

describe('DockedScreenBar terminal tabs', () => {
	const state = {
		visible: true,
		tabs: [
			{ id: 't1', title: 'zsh', dot: 'running' as const },
			{ id: 't2', title: 'build', dot: 'error' as const },
		],
		activeId: 't2',
		voice: 'idle' as const,
		autocomplete: true,
		polish: false,
		llmReady: false,
	};

	it('renders tabs with the active one selected, only on terminal', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = state;
		const container = await mountBar();

		expect(
			byId(container, 'docked-terminal-select-t2')?.getAttribute(
				'aria-selected',
			),
		).toBe('true');
		expect(
			byId(container, 'docked-terminal-select-t1')?.getAttribute(
				'aria-selected',
			),
		).toBe('false');
		expect(byId(container, 'voice-state')).toBeNull();
		expect(byId(container, 'polish-toggle')?.disabled).toBe(true);
		expect(
			byId(container, 'autocomplete-toggle')?.getAttribute('aria-pressed'),
		).toBe('true');

		activeScreen.value = 'outbox';
		await nextTick();
		expect(byId(container, 'docked-terminal-tabs')).toBeNull();
	});

	it('does not render when hidden', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = { ...state, visible: false };
		const container = await mountBar();
		expect(byId(container, 'docked-terminal-tabs')).toBeNull();
	});

	it('shows the voice label', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = { ...state, voice: 'recording' };
		const container = await mountBar();
		expect(byId(container, 'voice-state')?.textContent).toBe('Listening…');
	});

	it('passes the tab id for select and close', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = state;
		const container = await mountBar();

		byId(container, 'docked-terminal-select-t1')!.click();
		byId(container, 'docked-terminal-close-t2')!.click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('terminal_header_action', {
			action: 'select',
			id: 't1',
		});
		expect(mockInvoke).toHaveBeenCalledWith('terminal_header_action', {
			action: 'close',
			id: 't2',
		});
	});

	it('sends new, autocomplete and polish without an id', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = { ...state, llmReady: true };
		const container = await mountBar();

		byId(container, 'docked-terminal-new')!.click();
		byId(container, 'autocomplete-toggle')!.click();
		byId(container, 'polish-toggle')!.click();
		await flush();
		for (const action of ['new', 'autocomplete', 'polish']) {
			expect(mockInvoke).toHaveBeenCalledWith('terminal_header_action', {
				action,
				id: null,
			});
		}
	});

	it('keeps drag regions off the buttons', async () => {
		activeScreen.value = 'terminal';
		terminalHeader.value = state;
		const container = await mountBar();
		container
			.querySelectorAll('[data-testid="docked-terminal-tabs"] button')
			.forEach((button) =>
				expect(button.hasAttribute('data-tauri-drag-region')).toBe(false),
			);
	});
});

describe('DockedScreenBar left edge', () => {
	const leftOf = (container: HTMLElement) =>
		(
			container.querySelector(
				'[data-testid="docked-screen-bar"]',
			) as HTMLElement
		).style.left;

	it('leaves the sidebar window controls uncovered without a native titlebar', async () => {
		mockNativeTitleBar = false;
		activeScreen.value = 'manager';
		const container = await mountBar();

		expect(leftOf(container)).toBe('max(var(--rail-w, 0px), 7rem)');
	});

	it('starts at the rail edge with a native titlebar', async () => {
		activeScreen.value = 'manager';
		const container = await mountBar();

		expect(leftOf(container)).toBe('var(--rail-w, 0px)');
	});
});

describe('DockedScreenBar suspend backdrop', () => {
	const backdropOf = (container: HTMLElement) =>
		container.querySelector(
			'[data-testid="docked-suspend-backdrop"]',
		) as HTMLElement | null;

	it('does not render when not suspended or when no docked screen is active', async () => {
		const container = await mountBar();
		expect(backdropOf(container)).toBeNull();

		dockedSuspended.value = true;
		await flush();
		expect(backdropOf(container)).toBeNull();

		dockedSuspended.value = false;
		activeScreen.value = 'manager';
		await flush();
		expect(backdropOf(container)).toBeNull();
	});

	it('covers the docked content area while suspended and clears on restore or route switch', async () => {
		activeScreen.value = 'manager';
		dockedSuspended.value = true;
		const container = await mountBar();

		const backdrop = backdropOf(container);
		expect(backdrop).not.toBeNull();
		expect(backdrop!.className).toContain('bg-surface');
		expect(backdrop!.className).toContain('z-[35]');
		expect(backdrop!.style.left).toBe('var(--rail-w, 0px)');
		expect(backdrop!.style.top).toBe('40px');

		dockedSuspended.value = false;
		await flush();
		expect(backdropOf(container)).toBeNull();

		dockedSuspended.value = true;
		await flush();
		expect(backdropOf(container)).not.toBeNull();

		activeScreen.value = null;
		await flush();
		expect(backdropOf(container)).toBeNull();
	});
});
