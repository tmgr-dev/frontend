/** @jest-environment jsdom */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick } from 'vue';
import { isEmbeddedMainScreen } from '../rail/railState';

const mockInvoke = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('lucide-vue-next', () => ({
	ClipboardCheck: { render: () => null },
	ExternalLink: { render: () => null },
	MessageSquare: { render: () => null },
	Send: { render: () => null },
	SquareTerminal: { render: () => null },
	Undo2: { render: () => null },
}));

const loadPlaceholder = () => {
	const filename = join(__dirname, '../PoppedOutPlaceholder.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'popped-out-placeholder' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'popped-out-placeholder',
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
	for (let i = 0; i < 4; i++) await Promise.resolve();
	await nextTick();
};

beforeEach(async () => {
	mockInvoke.mockReset();
	mockInvoke.mockResolvedValue(undefined);
	await setLocale('en', { persist: false });
	document.body.innerHTML = '';
});

describe('Embedded main screens routing & classification', () => {
	it('classifies all four desktop screens as embedded in main', () => {
		expect(isEmbeddedMainScreen('decisions')).toBe(true);
		expect(isEmbeddedMainScreen('outbox')).toBe(true);
		expect(isEmbeddedMainScreen('manager')).toBe(true);
		expect(isEmbeddedMainScreen('terminal')).toBe(true);
		expect(isEmbeddedMainScreen(null)).toBe(false);
	});

	it('wires lazy-loaded Decisions, Outbox, Manager, and Terminal plus PoppedOutPlaceholder in App.vue inside ShellLayout only', () => {
		const appSrc = readFileSync(join(__dirname, '../../../App.vue'), 'utf8');
		expect(appSrc).toContain("import('@/decisions/components/App.vue')");
		expect(appSrc).toContain("import('@/outbox/components/App.vue')");
		expect(appSrc).toContain("import('@/manager/App.vue')");
		expect(appSrc).toContain("import('@/terminal/TerminalScreen.vue')");
		expect(appSrc).toContain('<PoppedOutPlaceholder');
		expect(appSrc).toContain('<EmbeddedDecisions');
		expect(appSrc).toContain('<EmbeddedOutbox');
		expect(appSrc).toContain('<EmbeddedManager');
		expect(appSrc).toContain('<EmbeddedTerminal');
		expect(appSrc).not.toContain('DockedScreenBar');
	});
});

describe('PoppedOutPlaceholder', () => {
	it('renders the popped-out message and invokes screen_dock_back on Return here and screen_show on Focus window', async () => {
		const Placeholder = loadPlaceholder();
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp({
			render: () => h(Placeholder, { screen: 'outbox' }),
		});
		app.use(i18n).mount(container);
		await flush();

		const root = container.querySelector(
			'[data-testid="popped-out-placeholder"]',
		);
		expect(root).not.toBeNull();
		expect(root!.textContent).toContain('Outbox is open in a separate window');

		(
			container.querySelector(
				'[data-testid="popped-out-return"]',
			) as HTMLButtonElement
		).click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('screen_dock_back', {
			screen: 'outbox',
		});

		(
			container.querySelector(
				'[data-testid="popped-out-focus"]',
			) as HTMLButtonElement
		).click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('screen_show', {
			screen: 'outbox',
		});

		app.unmount();
	});
});

describe('Capability isolation for embedded screens', () => {
	const readCap = (name: string) =>
		JSON.parse(
			readFileSync(
				join(__dirname, '../../../../src-tauri/capabilities', `${name}.json`),
				'utf8',
			),
		);

	it('grants main access to decisions, outbox, manager, and terminal commands without loosening plugin-* isolation', () => {
		const decisions = readCap('decisions');
		const outbox = readCap('outbox');
		const manager = readCap('manager');
		const managerMain = readCap('manager-main');
		const terminal = readCap('terminal');
		const plugins = readCap('plugin-windows');
		const runnerMain = readCap('runner-main');

		expect(decisions.webviews).toContain('main');
		expect(decisions.webviews).toContain('decisions');
		expect(decisions.windows).not.toContain('plugin-*');

		expect(outbox.webviews).toContain('main');
		expect(outbox.webviews).toContain('outbox');
		expect(outbox.windows).not.toContain('plugin-*');

		expect(manager.webviews).toContain('main');
		expect(manager.webviews).toContain('manager');
		expect(manager.windows).not.toContain('plugin-*');

		expect(managerMain.webviews).toContain('main');
		expect(managerMain.webviews).toContain('manager');

		expect(terminal.webviews).toContain('main');
		expect(terminal.webviews).toContain('terminal');
		expect(terminal.windows).not.toContain('plugin-*');

		expect(runnerMain.permissions).toContain('allow-screen-dock-back');
		expect(plugins.permissions).toEqual(['allow-plugin-window-call']);
	});
});
