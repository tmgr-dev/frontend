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
import { localLlm } from '../stt/localLlm';
import { sttModels, sttSettings } from '../stt/talkMode';

jest.setTimeout(30000);
jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../../utils/desktop', () => ({ isDesktopApp: () => true }));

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
	if (id === './trust/trustHelpers')
		return require('../components/trust/trustHelpers');
	if (id === '../types') return require('../types');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const mountDom = async () => {
	await sttSettings.load();
	await sttModels.refresh();
	await localLlm.refresh();
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({
		render: () => h('div', [h(load('VoiceLlmSection'))]),
	}).use(i18n);
	app.mount(el);
	await flush();
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const flush = async () => {
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };
const { listen } = require('@tauri-apps/api/event') as { listen: jest.Mock };

const q = <T extends Element>(el: HTMLElement, sel: string) =>
	el.querySelector<T>(sel);
const click = async (el: Element | null) => {
	(el as HTMLElement).click();
	await flush();
};

const type = async (input: HTMLInputElement, value: string) => {
	input.value = value;
	input.dispatchEvent(new Event('input'));
	await nextTick();
};

const baseStt = (llm: Record<string, unknown> = {}) => ({
	engine: 'local',
	localModel: 'base',
	language: 'auto',
	sendMode: 'explicit',
	autoReadReplies: false,
	techNormalize: true,
	pttHotkey: 'Alt+Space',
	wakePhrases: '',
	sleepPhrases: '',
	sendPhrases: '',
	cloud: { baseUrl: '', model: 'whisper-1', allowRemote: false },
	llm: {
		enabled: true,
		baseUrl: 'http://127.0.0.1:11434/v1',
		model: 'qwen2.5:7b',
		allowRemote: false,
		resolveCommands: true,
		polishDictation: true,
		builtinModel: '',
		suggestCommands: false,
		suggestCommandsOrigin: '',
		...llm,
	},
	hasApiKey: false,
	hasLlmApiKey: false,
});

const backend = (llm: Record<string, unknown> = {}) => {
	invoke.mockImplementation(async (cmd: string, args: any) => {
		if (cmd === 'tts_settings_get')
			return {
				mode: 'off',
				http: { baseUrl: '', model: '', voice: '', allowRemote: false },
				command: { argv: [], timeoutSecs: 30 },
			};
		if (cmd === 'tts_external_health')
			return { configured: false, mode: 'off', healthy: true, lastError: null };
		if (cmd === 'manager_stt_settings_get') return baseStt(llm);
		if (cmd === 'manager_stt_settings_set')
			return { ...baseStt(llm), ...(args.input ?? {}) };
		if (cmd === 'manager_stt_models') return [];
		if (cmd === 'manager_llm_catalog') return [];
		if (cmd === 'manager_llm_status')
			return {
				state: 'stopped',
				supported: false,
				binaryInstalled: false,
				activeModelId: null,
				activeModelLabel: null,
				port: null,
				lastError: null,
			};
		return undefined;
	});
};

const saved = () =>
	invoke.mock.calls
		.filter(([cmd]) => cmd === 'manager_stt_settings_set')
		.map(([, args]) => args.input.llm)
		.pop();

const suggestBox = (el: HTMLElement) =>
	q<HTMLInputElement>(el, '.vt-llm-suggest input');

const setCount = () =>
	invoke.mock.calls.filter(([cmd]) => cmd === 'manager_stt_settings_set')
		.length;

describe('VoiceLlmSection command suggestions toggle', () => {
	const confirmMock = jest.fn();

	beforeEach(() => {
		invoke.mockReset();
		confirmMock.mockReset();
		window.confirm = confirmMock;
		listen.mockResolvedValue(() => undefined);
		sttModels.items = [];
		sttModels.loaded = false;
		sttSettings.saveError = null;
		localLlm.loaded = false;
		localLlm.items = [];
		localLlm.error = null;
		localLlm.downloading = false;
		localLlm.busy = false;
		localLlm.progress = {};
	});

	it('is off by default and enabled for a configured local endpoint', async () => {
		backend();
		const m = await mountDom();
		expect(suggestBox(m.el)!.checked).toBe(false);
		expect(suggestBox(m.el)!.disabled).toBe(false);
		expect(m.el.textContent).toContain('Not used for remote machines');
		m.unmount();
	});

	it('is absent when the LLM is off and disabled with a reason when it has no endpoint', async () => {
		backend({ enabled: false });
		const off = await mountDom();
		expect(suggestBox(off.el)).toBeNull();
		off.unmount();

		backend({ baseUrl: '' });
		const unconfigured = await mountDom();
		expect(suggestBox(unconfigured.el)!.disabled).toBe(true);
		expect(unconfigured.el.textContent).toContain(
			'Needs a model or an endpoint',
		);
		unconfigured.unmount();
	});

	it('saves the origin of a local endpoint with one call when turned on', async () => {
		backend();
		const m = await mountDom();
		await click(suggestBox(m.el));
		expect(suggestBox(m.el)!.checked).toBe(true);
		expect(confirmMock).not.toHaveBeenCalled();
		expect(setCount()).toBe(1);
		expect(saved()).toEqual(
			expect.objectContaining({
				suggestCommands: true,
				suggestCommandsOrigin: 'http://127.0.0.1:11434',
			}),
		);
		m.unmount();
	});

	it('asks inline before enabling for a remote host and stays off when cancelled', async () => {
		backend({ baseUrl: 'https://llm.example.com/v1' });
		const m = await mountDom();
		await click(suggestBox(m.el));
		expect(confirmMock).not.toHaveBeenCalled();
		expect(q(m.el, '.vt-llm-suggest-confirm')!.textContent).toContain(
			'llm.example.com',
		);
		expect(suggestBox(m.el)!.checked).toBe(false);
		expect(setCount()).toBe(0);
		await click(q(m.el, '.vt-llm-suggest-no'));
		expect(q(m.el, '.vt-llm-suggest-confirm')).toBeNull();
		expect(setCount()).toBe(0);
		m.unmount();
	});

	it('enables a remote host after the inline confirmation and saves its origin', async () => {
		backend({ baseUrl: 'https://llm.example.com/v1' });
		const m = await mountDom();
		await click(suggestBox(m.el));
		await click(q(m.el, '.vt-llm-suggest-ok'));
		expect(confirmMock).not.toHaveBeenCalled();
		expect(suggestBox(m.el)!.checked).toBe(true);
		expect(saved()).toEqual(
			expect.objectContaining({
				suggestCommands: true,
				suggestCommandsOrigin: 'https://llm.example.com:443',
			}),
		);
		m.unmount();
	});

	it.each([
		['https://llm.example.com', 'https://llm.example.com:443'],
		['http://localhost:11434', 'http://localhost:11434'],
		['http://localhost', 'http://localhost:80'],
		['HTTPS://LLM.Example.com/v1', 'https://llm.example.com:443'],
	])(
		'saves the origin of %s exactly as the backend canonicalises it',
		async (baseUrl, origin) => {
			backend({ baseUrl });
			const m = await mountDom();
			await click(suggestBox(m.el));
			if (q(m.el, '.vt-llm-suggest-ok')) {
				await click(q(m.el, '.vt-llm-suggest-ok'));
			}
			expect(saved()!.suggestCommandsOrigin).toBe(origin);
			m.unmount();
		},
	);

	it('clears the origin when turned off', async () => {
		backend({
			suggestCommands: true,
			suggestCommandsOrigin: 'http://127.0.0.1:11434',
		});
		const m = await mountDom();
		expect(suggestBox(m.el)!.checked).toBe(true);
		await click(suggestBox(m.el));
		expect(saved()).toEqual(
			expect.objectContaining({
				suggestCommands: false,
				suggestCommandsOrigin: '',
			}),
		);
		m.unmount();
	});

	it('turns itself off and says why when an applied endpoint change moves the origin', async () => {
		backend({
			suggestCommands: true,
			suggestCommandsOrigin: 'http://127.0.0.1:11434',
		});
		const m = await mountDom();
		expect(q(m.el, '.vt-llm-suggest-off')).toBeNull();
		await type(
			q<HTMLInputElement>(m.el, '.vt-llm-url')!,
			'http://localhost:11434/v1',
		);
		expect(suggestBox(m.el)!.checked).toBe(true);
		await click(q<HTMLInputElement>(m.el, '.vt-llm-custom .vs-apply-btn'));
		expect(saved()).toEqual(
			expect.objectContaining({
				suggestCommands: false,
				suggestCommandsOrigin: '',
			}),
		);
		expect(suggestBox(m.el)!.checked).toBe(false);
		expect(q(m.el, '.vt-llm-suggest-off')).not.toBeNull();
		m.unmount();
	});

	it('keeps the toggle on when the saved settings load', async () => {
		backend({
			suggestCommands: true,
			suggestCommandsOrigin: 'http://127.0.0.1:11434',
		});
		const m = await mountDom();
		expect(suggestBox(m.el)!.checked).toBe(true);
		m.unmount();
	});
});
