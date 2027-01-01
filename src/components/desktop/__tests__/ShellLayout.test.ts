/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick } from 'vue';

const loadShellLayout = () => {
	const filename = join(__dirname, '../ShellLayout.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const hasScript = Boolean(
		descriptor.script?.content.trim() || descriptor.scriptSetup?.content.trim(),
	);
	const script = hasScript
		? compileScript(descriptor, { id: 'shell-layout' })
		: null;
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'shell-layout',
		compilerOptions: script ? { bindingMetadata: script.bindings } : undefined,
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
		...(script ? run(script.content).default : {}),
		render: run(template.code).render,
	};
};

afterEach(() => {
	document.body.innerHTML = '';
});

describe('ShellLayout', () => {
	test('renders full-viewport CSS Grid with rail, docked, main, and statusbar slots', async () => {
		const ShellLayout = loadShellLayout();
		const container = document.createElement('div');
		document.body.appendChild(container);

		const app = createApp({
			render() {
				return h(ShellLayout, null, {
					rail: () => h('nav', { 'data-testid': 'slot-rail' }, 'Rail'),
					docked: () => h('div', { 'data-testid': 'slot-docked' }, 'Docked'),
					default: () => h('section', { 'data-testid': 'slot-main' }, 'Main'),
					statusbar: () =>
						h('footer', { 'data-testid': 'slot-statusbar' }, 'Status'),
				});
			},
		});
		app.mount(container);
		await nextTick();

		const root = container.querySelector(
			'[data-testid="desktop-shell-layout"]',
		) as HTMLElement;
		expect(root).not.toBeNull();
		expect(root.hasAttribute('data-desktop-shell')).toBe(true);
		expect(root.className).toContain('grid');
		expect(root.className).toContain('h-screen');
		expect(root.className).toContain('w-screen');
		expect(root.className).toContain('overflow-hidden');
		expect(root.className).toContain('grid-rows-[1fr_var(--statusbar-h)]');

		const main = container.querySelector(
			'[data-testid="desktop-shell-main"]',
		) as HTMLElement;
		expect(main).not.toBeNull();
		expect(main.className).toContain('min-w-0');
		expect(main.className).toContain('flex-1');
		expect(main.className).toContain('overflow-hidden');
		expect(main.className).toContain('flex-col');

		expect(
			container.querySelector('[data-testid="slot-rail"]')?.textContent,
		).toBe('Rail');
		expect(
			container.querySelector('[data-testid="slot-docked"]')?.textContent,
		).toBe('Docked');
		expect(main.querySelector('[data-testid="slot-main"]')?.textContent).toBe(
			'Main',
		);
		expect(
			container.querySelector('[data-testid="slot-statusbar"]')?.textContent,
		).toBe('Status');

		// Statusbar is a direct Grid child after the top row
		expect(root.children.length).toBe(2);
		expect(root.children[1].getAttribute('data-testid')).toBe('slot-statusbar');

		app.unmount();
	});

	test('App.vue wraps desktop app in ShellLayout with in-flow StatusBar and keeps Web SPA intact', () => {
		const appSrc = readFileSync(join(__dirname, '../../../App.vue'), 'utf8');
		expect(appSrc).toContain(
			'<ShellLayout v-if="isDesktop && $store.getters.canUseApp">',
		);
		expect(appSrc).toContain('<StatusBar in-flow />');
		expect(appSrc).toContain('<div v-else class="flex min-h-screen">');
	});

	test('Desktop TopBar in CustomSidebar.vue provides shell teleport slots and CommandPalette trigger', () => {
		const sidebarSrc = readFileSync(
			join(__dirname, '../../general/CustomSidebar.vue'),
			'utf8',
		);
		expect(sidebarSrc).toContain('id="shell-topbar-left"');
		expect(sidebarSrc).toContain('id="page-header-actions"');
		expect(sidebarSrc).toContain('id="shell-topbar-right"');
		expect(sidebarSrc).toContain('data-testid="shell-topbar-search"');
		expect(sidebarSrc).toContain('@click="openCommandPalette"');
	});
});
