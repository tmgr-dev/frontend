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
import { sttSettings } from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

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
	if (id === '../stt/commandRouter') return require('../stt/commandRouter');
	if (id === '../stt/talkMode') return require('../stt/talkMode');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const mountDom = () => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load('VoiceCommandTest')) }).use(
		i18n,
	);
	app.mount(el);
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const test_ = async (el: HTMLElement, phrase: string) => {
	const input = el.querySelector<HTMLInputElement>('.vct-input')!;
	input.value = phrase;
	input.dispatchEvent(new Event('input'));
	el.querySelector<HTMLFormElement>('form')!.dispatchEvent(
		new Event('submit', { cancelable: true }),
	);
	await nextTick();
	return el.querySelector('.vct-result');
};

describe('VoiceCommandTest', () => {
	afterEach(() => {
		sttSettings.settings.sendPhrases = '';
		sttSettings.settings.sleepPhrases = '';
		sttSettings.settings.techNormalize = false;
		sttSettings.settings.llm.enabled = false;
		sttSettings.settings.llm.resolveCommands = false;
	});

	it('shows the command the router picks for a phrase', async () => {
		const m = mountDom();
		const res = await test_(m.el, 'scroll down');
		expect(res?.querySelector('.vct-kind')?.textContent).toBe('scroll-down');
		expect(res?.querySelector('.vct-args')).toBeNull();
		m.unmount();
	});

	it('shows the arguments of a command', async () => {
		const m = mountDom();
		const res = await test_(m.el, 'copy the first snippet');
		expect(res?.querySelector('.vct-kind')?.textContent).toBe('copy-code');
		expect(res?.querySelector('.vct-args')?.textContent).toBe(
			'{"which":"first"}',
		);
		m.unmount();
	});

	it('reports no match for plain dictation', async () => {
		const m = mountDom();
		const res = await test_(m.el, 'the weather is nice today');
		expect(res?.querySelector('.vct-kind')).toBeNull();
		expect(res?.textContent).toContain('No command matched');
		m.unmount();
	});

	it('uses the custom send phrases from the voice settings', async () => {
		sttSettings.settings.sendPhrases = 'ship it';
		const m = mountDom();
		const res = await test_(m.el, 'ship it');
		expect(res?.querySelector('.vct-kind')?.textContent).toBe('send');
		m.unmount();
	});

	it('shows the text that would be dictated', async () => {
		const m = mountDom();
		const res = await test_(m.el, 'the weather is nice today');
		expect(res?.querySelector('.vct-text')?.textContent).toBe(
			'the weather is nice today',
		);
		m.unmount();
	});

	it('reports a room command without known rooms', async () => {
		const m = mountDom();
		const res = await test_(m.el, 'switch to alpha');
		expect(res?.querySelector('.vct-kind')?.textContent).toBe('room-not-found');
		m.unmount();
	});

	it('routes number commands only when the numbers overlay is on', async () => {
		const m = mountDom();
		const before = await test_(m.el, 'open 3');
		expect(before?.querySelector('.vct-kind')?.textContent).not.toBe(
			'number-open',
		);
		const box = m.el.querySelector<HTMLInputElement>('.vct-numbers')!;
		box.checked = true;
		box.dispatchEvent(new Event('change'));
		await nextTick();
		const after = await test_(m.el, 'open 3');
		expect(after?.querySelector('.vct-kind')?.textContent).toBe('number-open');
		m.unmount();
	});

	it('warns that the LLM may resolve a short unmatched phrase', async () => {
		sttSettings.settings.llm.enabled = true;
		sttSettings.settings.llm.resolveCommands = true;
		const m = mountDom();
		await test_(m.el, 'hello there');
		expect(m.el.querySelector('.vct-llm')).not.toBeNull();
		sttSettings.settings.llm.resolveCommands = false;
		await test_(m.el, 'hello there');
		expect(m.el.querySelector('.vct-llm')).toBeNull();
		m.unmount();
	});

	it('shows nothing for an empty phrase', async () => {
		const m = mountDom();
		expect(await test_(m.el, '  ')).toBeNull();
		m.unmount();
	});
});
