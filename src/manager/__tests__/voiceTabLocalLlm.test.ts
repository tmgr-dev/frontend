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
import { defaultSttSettings, sttModels, sttSettings } from '../stt/talkMode';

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
		render: () =>
			h('div', [h(load('VoiceSttSection')), h(load('VoiceLlmSection'))]),
	}).use(i18n);
	app.mount(el);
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

const catalogItem = (id: string, label: string, over = {}) => ({
	id,
	label,
	badge: 'balanced',
	fileName: `${id}.gguf`,
	sizeBytes: 2_500_000_000,
	installed: false,
	installing: false,
	custom: false,
	...over,
});

const catalog = (installedId?: string) =>
	[
		catalogItem('gemma-4-e4b', 'Gemma 4 E4B', { badge: 'fast' }),
		catalogItem('qwen-3.5-4b', 'Qwen 3.5 4B'),
		catalogItem('qwen-3.5-9b', 'Qwen 3.5 9B', {
			sizeBytes: 5_800_000_000,
			badge: 'quality',
		}),
	].map((m) => ({ ...m, installed: m.id === installedId }));

const llmStatus = (over = {}) => ({
	state: 'stopped',
	supported: true,
	binaryInstalled: true,
	activeModelId: null,
	activeModelLabel: null,
	port: null,
	lastError: null,
	...over,
});

const baseStt = (builtinModel = '') => ({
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
		baseUrl: '',
		model: 'qwen2.5:7b',
		allowRemote: false,
		resolveCommands: true,
		polishDictation: true,
		builtinModel,
	},
	hasApiKey: false,
	hasLlmApiKey: false,
});

const q = <T extends Element>(el: HTMLElement, sel: string) =>
	el.querySelector<T>(sel);
const segBtn = (el: HTMLElement, text: string) =>
	Array.from(
		el.querySelectorAll<HTMLButtonElement>('.vt-llm-modes .vs-seg-btn'),
	).find((b) => b.textContent?.trim() === text) ?? null;
const type = async (input: HTMLInputElement, value: string) => {
	input.value = value;
	input.dispatchEvent(new Event('input'));
	await nextTick();
};
const click = async (el: Element | null) => {
	(el as HTMLElement).click();
	await flush();
};

describe('VoiceTab built-in LLM panel', () => {
	let cat: ReturnType<typeof catalog>;
	let status: ReturnType<typeof llmStatus>;

	const backend = (builtinModel = '') => {
		invoke.mockImplementation(async (cmd: string, args: any) => {
			if (cmd === 'tts_settings_get')
				return {
					mode: 'off',
					http: { baseUrl: '', model: '', voice: '', allowRemote: false },
					command: { argv: [], timeoutSecs: 30 },
				};
			if (cmd === 'tts_external_health')
				return {
					configured: false,
					mode: 'off',
					healthy: true,
					lastError: null,
				};
			if (cmd === 'manager_stt_settings_get') return baseStt(builtinModel);
			if (cmd === 'manager_stt_settings_set')
				return { ...baseStt(builtinModel), ...(args.input ?? {}) };
			if (cmd === 'manager_stt_models') return [];
			if (cmd === 'manager_llm_catalog') return cat;
			if (cmd === 'manager_llm_status') return status;
			if (cmd === 'manager_llm_download') {
				cat = catalog(args.modelId);
				return '/m.gguf';
			}
			if (cmd === 'manager_llm_start') {
				status = llmStatus({
					state: 'running',
					activeModelId: args.modelId,
					activeModelLabel: 'Qwen 3.5 4B',
				});
				return status;
			}
			if (cmd === 'manager_llm_stop') {
				status = llmStatus();
				return status;
			}
			return undefined;
		});
	};

	beforeEach(() => {
		invoke.mockReset();
		listen.mockResolvedValue(() => undefined);
		cat = catalog();
		status = llmStatus();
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

	it('defaults to the built-in list and switches to Custom URL fields', async () => {
		backend();
		const m = await mountDom();
		await flush();
		expect(q(m.el, '.vt-llm-url')).toBeNull();
		const rows = m.el.querySelectorAll('.vt-llm-item');
		expect(rows).toHaveLength(3);
		expect(rows[1].textContent).toContain('Qwen 3.5 4B');
		expect(rows[1].textContent).toContain('Recommended');
		expect(rows[1].textContent).toContain('2.5 GB');
		expect(rows[2].textContent).toContain('5.8 GB');
		expect(q(m.el, '.vt-llm-resolve')).not.toBeNull();

		await click(segBtn(m.el, 'Custom URL'));
		expect(q(m.el, '.vt-llm-url')).not.toBeNull();
		expect(q(m.el, '.vt-llm-model')).not.toBeNull();
		expect(q(m.el, '.vt-llm-key')).not.toBeNull();
		expect(q(m.el, '.vt-llm-item')).toBeNull();
		expect(invoke).not.toHaveBeenCalledWith(
			'manager_stt_settings_set',
			expect.anything(),
		);

		await click(segBtn(m.el, 'Built-in'));
		expect(q(m.el, '.vt-llm-url')).toBeNull();
		m.unmount();
	});

	it('download click calls invoke, then selects, starts and saves', async () => {
		backend();
		const m = await mountDom();
		await flush();
		await click(q(m.el, '[data-model="qwen-3.5-4b"] .vt-llm-download'));
		await flush();
		expect(invoke).toHaveBeenCalledWith('manager_llm_download', {
			modelId: 'qwen-3.5-4b',
		});
		expect(invoke).toHaveBeenCalledWith('manager_llm_start', {
			modelId: 'qwen-3.5-4b',
		});
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({
				llm: expect.objectContaining({ builtinModel: 'qwen-3.5-4b' }),
			}),
		});
		expect(q(m.el, '.vt-llm-status')!.textContent).toContain('Server running');
		expect(q(m.el, '.vt-llm-status')!.textContent).toContain('Qwen 3.5 4B');
		expect(q(m.el, '.vt-llm-stop')).not.toBeNull();
		m.unmount();
	});

	it('opens in built-in mode when builtinModel is set and shows delete', async () => {
		cat = catalog('qwen-3.5-4b');
		backend('qwen-3.5-4b');
		const m = await mountDom();
		await flush();
		await flush();
		expect(q(m.el, '.vt-llm-url')).toBeNull();
		const radio = q<HTMLInputElement>(
			m.el,
			'[data-model="qwen-3.5-4b"] .vt-llm-radio',
		)!;
		expect(radio.checked).toBe(true);
		expect(q(m.el, '[data-model="qwen-3.5-4b"] .vt-llm-delete')).not.toBeNull();
		expect(q<HTMLButtonElement>(m.el, '.vt-llm-start')!.disabled).toBe(false);
		m.unmount();
	});

	it('opens in Custom URL mode when saved settings arrive after mount', async () => {
		backend();
		const base = invoke.getMockImplementation()!;
		invoke.mockImplementation(async (cmd: string, args: any) => {
			if (cmd === 'manager_stt_settings_get') {
				const s = baseStt();
				s.llm.baseUrl = 'http://127.0.0.1:11434/v1';
				return s;
			}
			return base(cmd, args);
		});
		sttSettings.settings = defaultSttSettings();
		sttSettings.loaded = false;
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () => h(load('VoiceLlmSection')),
		}).use(i18n);
		app.mount(el);
		await flush();
		await sttSettings.load();
		await flush();
		expect(q(el, '.vt-llm-url')).not.toBeNull();
		app.unmount();
		el.remove();
	});

	it('segmented control moves with arrow keys', async () => {
		cat = catalog('qwen-3.5-4b');
		backend('qwen-3.5-4b');
		const m = await mountDom();
		await flush();
		const builtin = segBtn(m.el, 'Built-in')!;
		builtin.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }),
		);
		await flush();
		expect(q(m.el, '.vt-llm-url')).not.toBeNull();
		m.unmount();
	});

	it('Custom URL is a draft until Apply, which clears builtinModel and stops the server', async () => {
		cat = catalog('qwen-3.5-4b');
		status = llmStatus({ state: 'running', activeModelLabel: 'Qwen 3.5 4B' });
		backend('qwen-3.5-4b');
		const m = await mountDom();
		await flush();
		await click(segBtn(m.el, 'Custom URL'));
		expect(invoke).not.toHaveBeenCalledWith(
			'manager_stt_settings_set',
			expect.anything(),
		);
		await type(
			q<HTMLInputElement>(m.el, '.vt-llm-url')!,
			'http://127.0.0.1:11434/v1',
		);
		await click(q(m.el, '.vt-llm-custom .vs-apply-btn'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({
				llm: expect.objectContaining({
					enabled: true,
					builtinModel: '',
					baseUrl: 'http://127.0.0.1:11434/v1',
				}),
			}),
		});
		expect(invoke).toHaveBeenCalledWith('manager_llm_stop');
		m.unmount();
	});

	it('turning the Voice LLM off patches enabled only', async () => {
		cat = catalog('qwen-3.5-4b');
		backend('qwen-3.5-4b');
		const m = await mountDom();
		await click(q(m.el, '.vt-llm-enabled input'));
		const calls = invoke.mock.calls.filter(
			([c]) => c === 'manager_stt_settings_set',
		);
		expect(calls).toHaveLength(1);
		expect(calls[0][1].input.llm.enabled).toBe(false);
		expect(calls[0][1].input.llm.builtinModel).toBe('qwen-3.5-4b');
		m.unmount();
	});

	it('shows only the unsupported note when the platform is unsupported', async () => {
		status = llmStatus({ supported: false });
		backend();
		const m = await mountDom();
		await flush();
		expect(q(m.el, '.vt-llm-unsupported')).not.toBeNull();
		expect(q(m.el, '.vt-llm-modes')).toBeNull();
		expect(q(m.el, '.vt-llm-url')).not.toBeNull();
		m.unmount();
	});

	it('shows the start error with role alert', async () => {
		cat = catalog('qwen-3.5-4b');
		backend('qwen-3.5-4b');
		const base = invoke.getMockImplementation()!;
		invoke.mockImplementation(async (cmd: string, args: any) => {
			if (cmd === 'manager_llm_start') throw 'port busy';
			return base(cmd, args);
		});
		const m = await mountDom();
		await flush();
		await flush();
		await click(q(m.el, '.vt-llm-start'));
		await flush();
		expect(q(m.el, '.vt-llm-error')!.getAttribute('role')).toBe('alert');
		expect(q(m.el, '.vt-llm-error')!.textContent).toContain('port busy');
		m.unmount();
	});
});
