/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';

const componentsDir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(componentsDir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue')) {
		const name = id.replace(/^\.\//, '').replace(/\.vue$/, '');
		return { __esModule: true, default: load(name) };
	}
	if (id === 'vue') return require('vue');
	if (id.startsWith('./') || id.startsWith('../')) {
		return require(join(componentsDir, id));
	}
	return require(id);
};

const mountPopover = (props: Record<string, unknown>) => {
	const InlineReplyPopover = load('InlineReplyPopover');
	const host = document.createElement('div');
	host.className = 'manager';
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: true,
		locale: 'en',
		messages: { en: { manager } },
	});
	const app = createApp({
		render: () => h(InlineReplyPopover, props),
	});
	app.use(i18n);
	app.mount(host);
	return {
		host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

describe('InlineReplyPopover', () => {
	it('renders pill above the selection with vertical clearance and emits open-compose on click', async () => {
		const onOpenCompose = jest.fn();
		const mounted = mountPopover({
			mode: 'pill',
			anchorRect: {
				top: 220,
				bottom: 240,
				left: 160,
				right: 320,
				width: 160,
				height: 20,
			},
			excerpt: 'Selected text',
			onOpenCompose,
		});
		await nextTick();

		const pill = mounted.host.querySelector<HTMLElement>('.reply-float-pill');
		const btn = mounted.host.querySelector<HTMLButtonElement>(
			'.reply-float-pill .reply-pill-btn',
		);
		expect(pill).not.toBeNull();
		expect(btn).not.toBeNull();
		expect(btn!.textContent).toContain('Reply');
		expect(pill!.style.top).toBe('210px');
		expect(pill!.style.transform).toBe('translateY(-100%)');

		btn!.click();
		expect(onOpenCompose).toHaveBeenCalledTimes(1);

		mounted.unmount();
	});

	it('flips pill below the selection when near the top of the viewport', async () => {
		const mounted = mountPopover({
			mode: 'pill',
			anchorRect: {
				top: 20,
				bottom: 40,
				left: 160,
				right: 320,
				width: 160,
				height: 20,
			},
			excerpt: 'Top line text',
		});
		await nextTick();

		const pill = mounted.host.querySelector<HTMLElement>('.reply-float-pill');
		expect(pill).not.toBeNull();
		expect(pill!.style.top).toBe('50px');
		expect(pill!.style.transform).toBe('');

		mounted.unmount();
	});

	it('styles reply pill with specificity above .manager button and opaque light/dark surfaces', () => {
		const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');
		const pillRule = css.match(
			/\.reply-float-pill\s+\.reply-pill-btn\s*\{[^}]*\}/,
		)?.[0];
		const darkPillRule = css.match(
			/html\.dark\s+\.reply-float-pill\s+\.reply-pill-btn\s*\{[^}]*\}/,
		)?.[0];
		const darkPillHoverRule = css.match(
			/html\.dark\s+\.reply-float-pill\s+\.reply-pill-btn:hover\s*\{[^}]*\}/,
		)?.[0];

		expect(pillRule).toBeDefined();
		expect(pillRule).toMatch(/background:\s*#ffffff;/);
		expect(pillRule).toMatch(/border:\s*1px solid/);
		expect(pillRule).toMatch(/box-shadow:/);

		expect(darkPillRule).toBeDefined();
		expect(darkPillRule).toMatch(/background:\s*#[0-9a-f]{6};/i);
		expect(darkPillRule).toMatch(/color:\s*#[0-9a-f]{6};/i);
		expect(darkPillRule).toMatch(/border-color:/);
		expect(darkPillRule).toMatch(/box-shadow:/);
		expect(darkPillHoverRule).toBeDefined();

		const inlineReplyBlock = css.slice(
			css.indexOf('/* Unified Inline Multi-Reply'),
			css.indexOf('.manager .reply-chips'),
		);
		expect(inlineReplyBlock).not.toMatch(/var\(--border\b/);
		expect(inlineReplyBlock).not.toMatch(/var\(--accent\b/);
	});
});
