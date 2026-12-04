/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick } from 'vue';
import { activeScreen, decisionsTabs } from '../rail/activeScreen';

const mockInvoke = jest.fn();

jest.mock('@/utils/desktop', () => ({
	hasNativeTitleBar: () => true,
	isDesktopApp: () => true,
}));

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('lucide-vue-next', () => ({
	ExternalLink: { render: () => null },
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
					default: request.includes('DockedDecisionsTabs')
						? loadSfc('DockedDecisionsTabs.vue')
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
	decisionsTabs.value = null;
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
