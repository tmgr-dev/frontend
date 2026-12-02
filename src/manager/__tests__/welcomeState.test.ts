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

const dir = join(__dirname, '..', 'components');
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
	const filename = join(dir, `${name}.vue`);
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
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === '../types') return require('../types');
	if (id === '../newSession') return require('../newSession');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const mountView = (name: string, props: Record<string, unknown>) => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load(name), props) }).use(i18n);
	app.mount(el);
	return {
		el,
		done: () => {
			app.unmount();
			el.remove();
		},
	};
};

describe('WelcomeState.vue', () => {
	it('shows the first-run copy and a New session button that emits', async () => {
		const events: string[] = [];
		const { el, done } = mountView('WelcomeState', {
			hasRooms: false,
			onNewSession: () => events.push('new-session'),
		});
		await nextTick();

		expect(el.textContent).toContain(manager.welcome.title);
		expect(el.textContent).toContain(manager.welcome.hint);
		const cta = el.querySelector('button.btn.pri') as HTMLButtonElement;
		expect(cta.textContent?.trim()).toBe(manager.list.newSession);
		cta.click();
		expect(events).toEqual(['new-session']);
		done();
	});

	it('asks to pick a chat when rooms exist but none is selected', async () => {
		const { el, done } = mountView('WelcomeState', { hasRooms: true });
		await nextTick();

		expect(el.textContent).toContain(manager.welcome.pick);
		expect(el.textContent).not.toContain(manager.welcome.hint);
		done();
	});
});

describe('SearchPanel.vue close', () => {
	it('emits close from the Esc button', async () => {
		const events: string[] = [];
		const { el, done } = mountView('SearchPanel', {
			query: '',
			onClose: () => events.push('close'),
		});
		await nextTick();

		(el.querySelector('button.sclose') as HTMLButtonElement).click();
		expect(events).toEqual(['close']);
		done();
	});

	it('hides the in-chat scope when no chat is open', async () => {
		const { el, done } = mountView('SearchPanel', { query: '' });
		await nextTick();

		expect(el.querySelectorAll('.sfil button:not(.off)')).toHaveLength(1);
		done();
	});
});
