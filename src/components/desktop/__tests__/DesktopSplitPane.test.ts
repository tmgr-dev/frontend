/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, ref } from 'vue';

const loadSplitPane = () => {
	const filename = join(__dirname, '../DesktopSplitPane.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'desktop-split-pane' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'desktop-split-pane',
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

const mountSplitPane = async (props: Record<string, unknown> = {}) => {
	const DesktopSplitPane = loadSplitPane();
	const container = document.createElement('div');
	document.body.appendChild(container);
	const widths: number[] = [];
	const collapsedEvents: boolean[] = [];

	const app = createApp({
		render() {
			return h(
				DesktopSplitPane,
				{
					...props,
					'onUpdate:width': (w: number) => widths.push(w),
					'onUpdate:collapsed': (c: boolean) => collapsedEvents.push(c),
				},
				{
					sidebar: () => h('div', { 'data-testid': 'pane-sidebar' }, 'Sidebar'),
					default: () => h('div', { 'data-testid': 'pane-main' }, 'Content'),
				},
			);
		},
	});
	app.mount(container);
	await nextTick();
	return {
		container,
		widths,
		collapsedEvents,
		unmount: () => {
			app.unmount();
			container.remove();
		},
	};
};

beforeEach(() => {
	localStorage.clear();
});

afterEach(() => {
	document.body.innerHTML = '';
});

describe('DesktopSplitPane', () => {
	test('uses defaultWidth and reads persisted width from localStorage clamped to min/max', async () => {
		const first = await mountSplitPane({
			storageKey: 'test.split.a',
			defaultWidth: 280,
			minWidth: 200,
			maxWidth: 400,
		});
		const sidebar = first.container.querySelector(
			'[data-testid="desktop-split-pane-sidebar"]',
		) as HTMLElement;
		expect(sidebar.style.width).toBe('280px');
		first.unmount();

		localStorage.setItem('test.split.a', '350');
		const restored = await mountSplitPane({
			storageKey: 'test.split.a',
			defaultWidth: 280,
			minWidth: 200,
			maxWidth: 400,
		});
		expect(
			(
				restored.container.querySelector(
					'[data-testid="desktop-split-pane-sidebar"]',
				) as HTMLElement
			).style.width,
		).toBe('350px');
		restored.unmount();

		localStorage.setItem('test.split.a', '999');
		const clamped = await mountSplitPane({
			storageKey: 'test.split.a',
			defaultWidth: 280,
			minWidth: 200,
			maxWidth: 400,
		});
		expect(
			(
				clamped.container.querySelector(
					'[data-testid="desktop-split-pane-sidebar"]',
				) as HTMLElement
			).style.width,
		).toBe('400px');
		clamped.unmount();
	});

	test('resizes via pointer drag, clamps to min/max, and persists on pointerup', async () => {
		const { container, widths, unmount } = await mountSplitPane({
			storageKey: 'test.split.drag',
			defaultWidth: 260,
			minWidth: 180,
			maxWidth: 360,
		});
		const handle = container.querySelector(
			'[data-testid="desktop-split-pane-handle"]',
		) as HTMLElement;
		const sidebar = container.querySelector(
			'[data-testid="desktop-split-pane-sidebar"]',
		) as HTMLElement;

		handle.dispatchEvent(
			new MouseEvent('pointerdown', { button: 0, clientX: 260, bubbles: true }),
		);
		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 320 }));
		await nextTick();
		expect(sidebar.style.width).toBe('320px');
		expect(widths).toContain(320);

		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 600 }));
		await nextTick();
		expect(sidebar.style.width).toBe('360px');

		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 50 }));
		await nextTick();
		expect(sidebar.style.width).toBe('180px');

		window.dispatchEvent(new MouseEvent('pointerup'));
		await nextTick();
		expect(localStorage.getItem('test.split.drag')).toBe('180');

		// Further pointermove after pointerup does nothing
		window.dispatchEvent(new MouseEvent('pointermove', { clientX: 300 }));
		await nextTick();
		expect(sidebar.style.width).toBe('180px');

		unmount();
	});

	test('supports keyboard resizing and double-click reset on the separator', async () => {
		const { container, unmount } = await mountSplitPane({
			storageKey: 'test.split.kbd',
			defaultWidth: 260,
			minWidth: 200,
			maxWidth: 320,
		});
		const handle = container.querySelector(
			'[data-testid="desktop-split-pane-handle"]',
		) as HTMLElement;
		const sidebar = container.querySelector(
			'[data-testid="desktop-split-pane-sidebar"]',
		) as HTMLElement;

		expect(handle.getAttribute('role')).toBe('separator');
		expect(handle.getAttribute('aria-orientation')).toBe('vertical');
		expect(handle.getAttribute('aria-valuenow')).toBe('260');

		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight' }));
		await nextTick();
		expect(sidebar.style.width).toBe('276px');
		expect(localStorage.getItem('test.split.kbd')).toBe('276');

		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home' }));
		await nextTick();
		expect(sidebar.style.width).toBe('200px');

		handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'End' }));
		await nextTick();
		expect(sidebar.style.width).toBe('320px');

		handle.dispatchEvent(new MouseEvent('dblclick'));
		await nextTick();
		expect(sidebar.style.width).toBe('260px');

		unmount();
	});

	test('toggles collapsed state on Cmd+\\ / Ctrl+\\ only when hotkeyActive is true', async () => {
		const inactive = await mountSplitPane({ hotkeyActive: false });
		window.dispatchEvent(
			new KeyboardEvent('keydown', {
				code: 'Backslash',
				metaKey: true,
				bubbles: true,
			}),
		);
		await nextTick();
		expect(
			inactive.container.querySelector(
				'[data-testid="desktop-split-pane-sidebar"]',
			),
		).not.toBeNull();
		expect(inactive.collapsedEvents).toEqual([]);
		inactive.unmount();

		const active = await mountSplitPane({ hotkeyActive: true });
		window.dispatchEvent(
			new KeyboardEvent('keydown', {
				code: 'Backslash',
				metaKey: true,
				bubbles: true,
			}),
		);
		await nextTick();
		expect(
			active.container.querySelector(
				'[data-testid="desktop-split-pane-sidebar"]',
			),
		).toBeNull();
		expect(active.collapsedEvents).toEqual([true]);

		window.dispatchEvent(
			new KeyboardEvent('keydown', {
				code: 'Backslash',
				ctrlKey: true,
				bubbles: true,
			}),
		);
		await nextTick();
		expect(
			active.container.querySelector(
				'[data-testid="desktop-split-pane-sidebar"]',
			),
		).not.toBeNull();
		expect(active.collapsedEvents).toEqual([true, false]);

		active.unmount();
	});

	test('respects controlled collapsed prop', async () => {
		const DesktopSplitPane = loadSplitPane();
		const collapsed = ref(true);
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp({
			render() {
				return h(
					DesktopSplitPane,
					{ collapsed: collapsed.value },
					{
						sidebar: () => h('div', 'Sidebar'),
						default: () => h('div', 'Main'),
					},
				);
			},
		});
		app.mount(container);
		await nextTick();
		expect(
			container.querySelector('[data-testid="desktop-split-pane-sidebar"]'),
		).toBeNull();

		collapsed.value = false;
		await nextTick();
		expect(
			container.querySelector('[data-testid="desktop-split-pane-sidebar"]'),
		).not.toBeNull();
		app.unmount();
	});
});
