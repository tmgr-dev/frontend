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

import { talkV4 } from '../stt/talkV4Settings';

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };
const { listen } = require('@tauri-apps/api/event') as { listen: jest.Mock };

const flush = async () => {
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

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
	await flush();
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

const q = <T extends Element>(el: HTMLElement, sel: string) =>
	el.querySelector<T>(sel);
const click = async (el: Element | null) => {
	expect(el).not.toBeNull();
	(el as HTMLElement).click();
	await flush();
};
const type = async (
	input: HTMLInputElement | HTMLSelectElement,
	value: string,
) => {
	input.value = value;
	input.dispatchEvent(
		new Event(input.tagName === 'SELECT' ? 'change' : 'input'),
	);
	await flush();
};
const segBtn = (el: HTMLElement, group: string, text: string) =>
	Array.from(
		el.querySelectorAll<HTMLButtonElement>(`${group} .vs-seg-btn`),
	).find((b) => b.textContent?.trim() === text) ?? null;
const switchOf = (el: HTMLElement, cls: string) =>
	q<HTMLInputElement>(el, `.${cls} input[type=checkbox]`);

const MODELS = [
	['tiny', 'Whisper Tiny (multilingual)', 103_609_903],
	['base', 'Whisper Base (multilingual)', 160_609_290],
	['small', 'Whisper Small (multilingual)', 375_485_327],
	['medium', 'Whisper Medium (multilingual)', 946_072_270],
	['turbo', 'Whisper large-v3-turbo (multilingual)', 1_036_613_791],
	['gigaam', 'GigaAM v4 (Russian + IT, offline)', 247_400_177],
] as const;

const modelList = (over: Record<string, Record<string, unknown>> = {}) =>
	MODELS.map(([model, label, sizeBytes]) => ({
		model,
		label,
		supported: true,
		installed: model === 'base',
		installing: false,
		sizeBytes,
		...(over[model] ?? {}),
	}));

const stt = (over: Record<string, any> = {}) => ({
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
	allowBackgroundFocus: false,
	focusPhrases: '',
	inputDeviceId: '',
	hasApiKey: false,
	hasLlmApiKey: false,
	...over,
	cloud: {
		baseUrl: '',
		model: 'whisper-1',
		allowRemote: false,
		...(over.cloud ?? {}),
	},
	llm: {
		enabled: false,
		baseUrl: '',
		model: 'qwen2.5:7b',
		allowRemote: false,
		resolveCommands: true,
		polishDictation: true,
		builtinModel: '',
		suggestCommands: false,
		suggestCommandsOrigin: '',
		...(over.llm ?? {}),
	},
});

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

const catalog = (installedId?: string) =>
	[
		['gemma-4-e4b', 'Gemma 4 E4B', 'fast'],
		['qwen-3.5-4b', 'Qwen 3.5 4B', 'balanced'],
	].map(([id, label, badge]) => ({
		id,
		label,
		badge,
		fileName: `${id}.gguf`,
		sizeBytes: 2_500_000_000,
		installed: id === installedId,
		installing: false,
		custom: false,
	}));

let current: ReturnType<typeof stt>;
let models: ReturnType<typeof modelList>;
let failSet = false;

const setup = (
	over: Record<string, any> = {},
	extra: { models?: typeof models; catalog?: unknown[] } = {},
) => {
	current = stt(over);
	models = extra.models ?? modelList();
	failSet = false;
	invoke.mockImplementation(async (cmd: string, args: any) => {
		if (cmd === 'manager_stt_settings_get') return current;
		if (cmd === 'manager_stt_settings_set') {
			if (failSet) throw 'Could not apply: bad URL';
			const { apiKey, llmApiKey, ...rest } = args.input;
			current = {
				...current,
				...rest,
				hasApiKey: apiKey === undefined ? current.hasApiKey : apiKey !== '',
				hasLlmApiKey:
					llmApiKey === undefined ? current.hasLlmApiKey : llmApiKey !== '',
			};
			return current;
		}
		if (cmd === 'manager_stt_models') return models;
		if (cmd === 'manager_llm_catalog')
			return extra.catalog ?? catalog('qwen-3.5-4b');
		if (cmd === 'manager_llm_status') return llmStatus();
		if (cmd === 'manager_llm_start')
			return llmStatus({ state: 'running', activeModelLabel: 'Qwen 3.5 4B' });
		return undefined;
	});
};

const sets = () =>
	invoke.mock.calls
		.filter(([cmd]) => cmd === 'manager_stt_settings_set')
		.map(([, args]) => args.input);

describe('VoiceSttSection', () => {
	beforeEach(() => {
		invoke.mockReset();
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

	it('Clear key sends the saved STT endpoint, not the unapplied draft', async () => {
		setup({
			engine: 'cloud',
			hasApiKey: true,
			cloud: { baseUrl: 'http://127.0.0.1:8000', model: 'whisper-1' },
		});
		const m = await mountDom();
		await type(
			q<HTMLInputElement>(m.el, '.vt-stt-url')!,
			'http://typed.example',
		);
		await click(q(m.el, '.vt-stt-key-clear'));
		const last = sets().pop();
		expect(last.cloud.baseUrl).toBe('http://127.0.0.1:8000');
		expect(last.apiKey).toBe('');
		expect(q<HTMLInputElement>(m.el, '.vt-stt-url')!.value).toBe(
			'http://typed.example',
		);
		m.unmount();
	});

	it('Clear LLM key sends the saved LLM endpoint, not the unapplied draft', async () => {
		setup({
			hasLlmApiKey: true,
			llm: { enabled: true, baseUrl: 'http://127.0.0.1:11434/v1' },
		});
		const m = await mountDom();
		await type(
			q<HTMLInputElement>(m.el, '.vt-llm-url')!,
			'http://typed.example/v1',
		);
		await click(q(m.el, '.vt-llm-clear-key'));
		const last = sets().pop();
		expect(last.llm.baseUrl).toBe('http://127.0.0.1:11434/v1');
		expect(last.llmApiKey).toBe('');
		m.unmount();
	});

	it('picking a built-in model persists only llm fields and starts the server', async () => {
		setup({ llm: { enabled: true } });
		const m = await mountDom();
		await click(segBtn(m.el, '.vt-stt-engine', 'Server'));
		await type(q<HTMLInputElement>(m.el, '.vt-stt-url')!, 'http://half-typed');
		await click(q(m.el, '[data-model="qwen-3.5-4b"] .vt-llm-radio'));
		await flush();
		const last = sets().pop();
		expect(last.cloud.baseUrl).toBe('');
		expect(last.engine).toBe('local');
		expect(last.llm).toEqual(
			expect.objectContaining({
				enabled: true,
				builtinModel: 'qwen-3.5-4b',
				baseUrl: 'http://127.0.0.1:11434/v1',
			}),
		);
		expect(invoke).toHaveBeenCalledWith('manager_llm_start', {
			modelId: 'qwen-3.5-4b',
		});
		expect(q<HTMLInputElement>(m.el, '.vt-stt-url')!.value).toBe(
			'http://half-typed',
		);
		m.unmount();
	});

	it('shows the apply strip only for edits and Cancel restores the saved values', async () => {
		setup({
			engine: 'cloud',
			cloud: { baseUrl: 'http://127.0.0.1:8000', model: 'whisper-1' },
		});
		const m = await mountDom();
		expect(q(m.el, '.vt-stt-server .vs-apply')).toBeNull();
		await type(
			q<HTMLInputElement>(m.el, '.vt-stt-url')!,
			'http://127.0.0.1:9000',
		);
		expect(q(m.el, '.vt-stt-server .vs-apply')).not.toBeNull();
		await click(q(m.el, '.vt-stt-server .vs-cancel'));
		expect(q<HTMLInputElement>(m.el, '.vt-stt-url')!.value).toBe(
			'http://127.0.0.1:8000',
		);
		expect(q(m.el, '.vt-stt-server .vs-apply')).toBeNull();
		expect(sets()).toHaveLength(0);
		m.unmount();
	});

	it('Apply sends one set call, the key only when typed, and clears the key field', async () => {
		setup({
			engine: 'cloud',
			cloud: { baseUrl: 'http://127.0.0.1:8000', model: 'whisper-1' },
		});
		const m = await mountDom();
		await type(
			q<HTMLInputElement>(m.el, '.vt-stt-url')!,
			'http://127.0.0.1:9000',
		);
		await click(q(m.el, '.vt-stt-server .vs-apply-btn'));
		expect(sets()).toHaveLength(1);
		expect(sets()[0].engine).toBe('cloud');
		expect(sets()[0].cloud.baseUrl).toBe('http://127.0.0.1:9000');
		expect('apiKey' in sets()[0]).toBe(false);

		await type(q<HTMLInputElement>(m.el, '.vt-stt-apikey')!, 'sk-secret');
		await click(q(m.el, '.vt-stt-server .vs-apply-btn'));
		expect(sets()).toHaveLength(2);
		expect(sets()[1].apiKey).toBe('sk-secret');
		expect(q(m.el, '.vt-stt-key-saved')).not.toBeNull();
		expect(q(m.el, '.vt-stt-apikey')).toBeNull();
		m.unmount();
	});

	it('Server stays a draft until Apply; back to local patches instantly', async () => {
		setup();
		const m = await mountDom();
		await click(segBtn(m.el, '.vt-stt-engine', 'Server'));
		expect(sets()).toHaveLength(0);
		expect(
			q<HTMLButtonElement>(m.el, '.vt-stt-server .vs-apply-btn')!.disabled,
		).toBe(true);
		await type(
			q<HTMLInputElement>(m.el, '.vt-stt-url')!,
			'http://127.0.0.1:8000',
		);
		await click(q(m.el, '.vt-stt-server .vs-apply-btn'));
		expect(current.engine).toBe('cloud');
		await click(segBtn(m.el, '.vt-stt-engine', 'On this computer'));
		expect(sets()).toHaveLength(2);
		expect(sets()[1].engine).toBe('local');
		m.unmount();
	});

	it('blocks Apply for an outside server until remote is allowed', async () => {
		setup();
		const m = await mountDom();
		await click(segBtn(m.el, '.vt-stt-engine', 'Server'));
		await type(
			q<HTMLInputElement>(m.el, '.vt-stt-url')!,
			'https://api.example.com',
		);
		expect(
			q<HTMLButtonElement>(m.el, '.vt-stt-server .vs-apply-btn')!.disabled,
		).toBe(true);
		expect(q(m.el, '.vt-stt-remote-blocked')).not.toBeNull();
		await click(switchOf(m.el, 'vt-stt-remote'));
		expect(
			q<HTMLButtonElement>(m.el, '.vt-stt-server .vs-apply-btn')!.disabled,
		).toBe(false);
		const links = Array.from(m.el.querySelectorAll('.vt-stt-cloud-links a'));
		expect(links.length).toBeGreaterThanOrEqual(4);
		for (const a of links)
			expect(a.getAttribute('rel')).toBe('noopener noreferrer');
		m.unmount();
	});

	it('instant controls send exactly one set call each', async () => {
		setup({ llm: { enabled: true, baseUrl: 'http://127.0.0.1:11434/v1' } });
		const m = await mountDom();
		await type(q<HTMLSelectElement>(m.el, '.vt-stt-lang')!, 'ru');
		expect(sets()).toHaveLength(1);
		expect(sets()[0].language).toBe('ru');
		await click(switchOf(m.el, 'vt-stt-technorm'));
		expect(sets()).toHaveLength(2);
		expect(sets()[1].techNormalize).toBe(false);
		expect(sets()[1].language).toBe('ru');
		await click(switchOf(m.el, 'vt-llm-resolve'));
		expect(sets()).toHaveLength(3);
		expect(sets()[2].llm.resolveCommands).toBe(false);
		expect(sets()[2].llm.polishDictation).toBe(true);
		await click(switchOf(m.el, 'vt-llm-polish'));
		expect(sets()).toHaveLength(4);
		expect(sets()[3].llm.polishDictation).toBe(false);
		m.unmount();
	});

	it('forces the control back and shows the error when a save fails', async () => {
		setup();
		const m = await mountDom();
		failSet = true;
		await click(switchOf(m.el, 'vt-stt-technorm'));
		expect(switchOf(m.el, 'vt-stt-technorm')!.checked).toBe(true);
		expect(m.el.textContent).toContain('Could not apply: bad URL');
		const lang = q<HTMLSelectElement>(m.el, '.vt-stt-lang')!;
		await type(lang, 'en');
		expect(lang.value).toBe('auto');
		m.unmount();
	});

	it('lists all six local STT models including GigaAM even with an empty catalog', async () => {
		setup({}, { models: [] });
		const m = await mountDom();
		const radios = Array.from(
			m.el.querySelectorAll<HTMLInputElement>('.vt-stt-model'),
		);
		expect(radios.map((r) => r.value)).toEqual([
			'tiny',
			'base',
			'small',
			'medium',
			'turbo',
			'gigaam',
		]);
		expect(q(m.el, '.vt-stt-pack-turbo')!.textContent).toContain(
			'large-v3-turbo',
		);
		expect(q(m.el, '.vt-stt-pack-gigaam')!.textContent).toContain('GigaAM');
		m.unmount();
	});

	it('selects, installs, and removes GigaAM offline model', async () => {
		setup({}, { models: modelList({ gigaam: { installed: false } }) as never });
		const m = await mountDom();
		await click(q(m.el, '.vt-stt-pack-gigaam .vt-stt-model'));
		expect(sets()).toHaveLength(1);
		expect(sets()[0].localModel).toBe('gigaam');
		expect(q(m.el, '.vt-stt-pack-gigaam .vt-stt-missing')).not.toBeNull();
		await click(q(m.el, '.vt-stt-pack-gigaam .vt-stt-download'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_install', {
			model: 'gigaam',
		});
		sttModels.items = modelList({ gigaam: { installed: true } }) as never;
		await flush();
		await click(q(m.el, '.vt-stt-pack-gigaam .vt-stt-delete'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_remove', {
			model: 'gigaam',
		});
		m.unmount();
	});

	it('picks a model instantly and blocks picking during a download', async () => {
		setup();
		const m = await mountDom();
		await click(q(m.el, '.vt-stt-pack-small .vt-stt-model'));
		expect(sets()).toHaveLength(1);
		expect(sets()[0].localModel).toBe('small');
		expect(q(m.el, '.vt-stt-pack-small .vt-stt-missing')).not.toBeNull();
		sttModels.items = modelList({ turbo: { installing: true } }) as never;
		await flush();
		const radio = q<HTMLInputElement>(
			m.el,
			'.vt-stt-pack-medium .vt-stt-model',
		)!;
		expect(radio.disabled).toBe(true);
		expect(q(m.el, '.vt-stt-pack-turbo .vt-stt-cancel')).not.toBeNull();
		m.unmount();
	});

	it('installs, cancels, removes and retries models', async () => {
		setup(
			{},
			{ models: modelList({ medium: { error: 'connection reset' } }) as never },
		);
		const m = await mountDom();
		sttModels.items.find((x) => x.model === 'medium')!.error =
			'connection reset';
		await flush();
		await click(q(m.el, '.vt-stt-pack-turbo .vt-stt-download'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_install', {
			model: 'turbo',
		});
		await click(q(m.el, '.vt-stt-pack-base .vt-stt-delete'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_remove', {
			model: 'base',
		});
		expect(q(m.el, '.vt-stt-pack-medium .vt-stt-error')!.textContent).toContain(
			'connection reset',
		);
		await click(q(m.el, '.vt-stt-pack-medium .vt-stt-retry'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_install', {
			model: 'medium',
		});
		sttModels.items = modelList({ turbo: { installing: true } }) as never;
		await flush();
		await click(q(m.el, '.vt-stt-pack-turbo .vt-stt-cancel'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_cancel_install', {
			model: 'turbo',
		});
		m.unmount();
	});

	it('enumerates microphones, refreshes on devicechange and persists the choice', async () => {
		setup({ inputDeviceId: 'gone-1' });
		const original = navigator.mediaDevices;
		const listeners: Array<() => void> = [];
		const removeEventListener = jest.fn();
		const devices: MediaDeviceInfo[] = [
			{
				deviceId: 'default',
				kind: 'audioinput',
				label: 'Default',
				groupId: 'g',
			},
			{ deviceId: 'usb-1', kind: 'audioinput', label: 'USB Mic', groupId: 'g' },
		] as MediaDeviceInfo[];
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: {
				enumerateDevices: jest.fn(async () => devices),
				addEventListener: jest.fn((ev: string, cb: () => void) => {
					if (ev === 'devicechange') listeners.push(cb);
				}),
				removeEventListener,
			},
		});
		const m = await mountDom();
		const select = q<HTMLSelectElement>(m.el, '.vt-stt-device')!;
		expect(Array.from(select.options).map((o) => o.value)).toEqual([
			'',
			'usb-1',
			'gone-1',
		]);
		expect(select.options[2].textContent).toContain('Unavailable');
		expect(q(m.el, '.vt-stt-device-missing')).not.toBeNull();
		devices.push({
			deviceId: 'bt-2',
			kind: 'audioinput',
			label: 'AirPods',
			groupId: 'g',
		} as MediaDeviceInfo);
		listeners.forEach((cb) => cb());
		await flush();
		expect(select.options).toHaveLength(4);
		await type(select, 'bt-2');
		expect(sets().pop().inputDeviceId).toBe('bt-2');
		m.unmount();
		expect(removeEventListener).toHaveBeenCalled();
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: original,
		});
	});

	it('toggles talk extras and edits the dictionary without touching the backend', async () => {
		setup();
		talkV4.update({
			selfCorrection: true,
			smartFormat: true,
			quietWhisper: false,
		});
		const m = await mountDom();
		await click(switchOf(m.el, 'tv4-quiet-whisper'));
		expect(talkV4.settings.quietWhisper).toBe(true);
		await click(switchOf(m.el, 'tv4-self-correction'));
		expect(talkV4.settings.selfCorrection).toBe(false);
		await click(switchOf(m.el, 'tv4-smart-format'));
		expect(talkV4.settings.smartFormat).toBe(false);
		const dict = q<HTMLTextAreaElement>(m.el, '.tv4-dictionary')!;
		dict.value = 'foo => Foo';
		dict.dispatchEvent(new Event('input'));
		await flush();
		expect(talkV4.settings.dictionary).toBe('foo => Foo');
		expect(sets()).toHaveLength(0);
		m.unmount();
	});
});
