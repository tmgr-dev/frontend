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
import { sttModels, sttSettings } from '../stt/talkMode';
import { externalVoice } from '../tts/externalVoice';
import { voicePacks } from '../tts/voicePack';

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

const mountDom = () => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load('VoiceTab')) }).use(i18n);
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

const settings = (mode: 'off' | 'http' | 'command') => ({
	mode,
	http: {
		baseUrl: 'http://127.0.0.1:8000/v1',
		model: 'silero',
		voice: 'xenia',
		allowRemote: false,
	},
	command: { argv: ['/usr/bin/piper', '--fast'], timeoutSecs: 20 },
});

const health = (over: Record<string, unknown> = {}) => ({
	configured: true,
	mode: 'http',
	healthy: true,
	lastError: null,
	...over,
});

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };
const { listen } = require('@tauri-apps/api/event') as { listen: jest.Mock };

const backend = (
	initial: ReturnType<typeof settings>,
	over: Record<string, unknown> = {},
) => {
	invoke.mockImplementation(
		async (cmd: string, args: { settings?: unknown }) => {
			if (cmd === 'tts_settings_get') return initial;
			if (cmd === 'tts_settings_set') return args.settings;
			if (cmd === 'tts_external_health') return health(over);
			return undefined;
		},
	);
};

const q = <T extends Element>(el: HTMLElement, sel: string) =>
	el.querySelector<T>(sel);
const type = async (
	input: HTMLInputElement | HTMLSelectElement,
	value: string,
) => {
	input.value = value;
	input.dispatchEvent(
		new Event(input instanceof HTMLSelectElement ? 'change' : 'input'),
	);
	await nextTick();
};
const click = async (btn: Element | null) => {
	(btn as HTMLElement).click();
	await flush();
};

describe('VoiceTab', () => {
	beforeEach(() => {
		invoke.mockReset();
		externalVoice.saveError = null;
		externalVoice.testError = null;
		externalVoice.testing = false;
		externalVoice.health = null;
	});

	it('shows no fields when the mode is off', async () => {
		backend(settings('off'), { mode: 'off', configured: false });
		const m = mountDom();
		await flush();
		expect(q<HTMLSelectElement>(m.el, '.vt-mode')?.value).toBe('off');
		expect(q(m.el, '.vt-url')).toBeNull();
		expect(q(m.el, '.vt-arg')).toBeNull();
		expect(m.el.textContent).toContain('Off');
		m.unmount();
	});

	it('shows the server fields in http mode without the warning for a loopback server', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		expect(q<HTMLInputElement>(m.el, '.vt-url')?.value).toBe(
			'http://127.0.0.1:8000/v1',
		);
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('silero');
		expect(q<HTMLInputElement>(m.el, '.vt-voice')?.value).toBe('xenia');
		expect(q<HTMLInputElement>(m.el, '.vt-remote')?.checked).toBe(false);
		expect(m.el.textContent).toContain('Allow non-local server');
		expect(q(m.el, '.vt-warn')).toBeNull();
		expect(q(m.el, '.vt-arg')).toBeNull();
		expect(m.el.textContent).toContain('Ready');
		m.unmount();
	});

	it('shows one input per argument in command mode with the stdin note', async () => {
		backend(settings('command'), { mode: 'command' });
		const m = mountDom();
		await flush();
		const args = m.el.querySelectorAll<HTMLInputElement>('.vt-arg');
		expect(Array.from(args).map((a) => a.value)).toEqual([
			'/usr/bin/piper',
			'--fast',
		]);
		expect(q<HTMLInputElement>(m.el, '.vt-timeout')?.value).toBe('20');
		expect(m.el.textContent).toContain(
			'The text is passed on standard input; the program must write a WAV file to standard output.',
		);
		expect(q(m.el, '.vt-url')).toBeNull();
		m.unmount();
	});

	it('adds and removes arguments and saves them as an array', async () => {
		backend(settings('command'), { mode: 'command' });
		const m = mountDom();
		await flush();
		await click(q(m.el, '.vt-add'));
		const args = m.el.querySelectorAll<HTMLInputElement>('.vt-arg');
		await type(args[2], '--out');
		await click(m.el.querySelectorAll('.vt-remove')[1]);
		await click(q(m.el, '.vt-save'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				mode: 'command',
				command: { argv: ['/usr/bin/piper', '--out'], timeoutSecs: 20 },
			}),
		});
		m.unmount();
	});

	it('saves the edited server settings', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		await click(q(m.el, '.vt-remote'));
		await click(q(m.el, '.vt-save'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				mode: 'http',
				http: expect.objectContaining({ model: 'other', allowRemote: true }),
			}),
		});
		m.unmount();
	});

	it('switching the mode reveals the matching fields', async () => {
		backend(settings('off'), { mode: 'off', configured: false });
		const m = mountDom();
		await flush();
		await type(q<HTMLSelectElement>(m.el, '.vt-mode')!, 'http');
		expect(q(m.el, '.vt-url')).not.toBeNull();
		await type(q<HTMLSelectElement>(m.el, '.vt-mode')!, 'command');
		expect(q(m.el, '.vt-url')).toBeNull();
		expect(q(m.el, '.vt-add')).not.toBeNull();
		m.unmount();
	});

	it('shows nothing when the native confirmation is cancelled', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'tts_settings_set') throw 'cancelled';
			return health();
		});
		await click(q(m.el, '.vt-save'));
		expect(q(m.el, '.vt-save-error')).toBeNull();
		m.unmount();
	});

	it('shows a save error', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'tts_settings_set') throw 'invalid base url';
			return health();
		});
		await click(q(m.el, '.vt-save'));
		expect(q(m.el, '.vt-save-error')?.textContent).toContain(
			'invalid base url',
		);
		m.unmount();
	});

	it('Test voice shows the backend error and the refreshed last error', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'tts_external_test') throw 'connection refused';
			return health({ healthy: false, lastError: 'connection refused' });
		});
		await click(q(m.el, '.vt-test'));
		expect(q(m.el, '.vt-test-error')?.textContent).toContain(
			'connection refused',
		);
		expect(q(m.el, '.vt-last-error')?.textContent).toContain(
			'Last error: connection refused',
		);
		expect(m.el.textContent).toContain('Not working');
		m.unmount();
	});

	it('Test voice plays the returned audio', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		const created: number[] = [];
		const g = globalThis as unknown as Record<string, unknown>;
		g.AudioContext = class {
			state = 'running';
			currentTime = 0;
			destination = {};
			constructor() {
				created.push(1);
			}
			createBufferSource() {
				return {
					connect: jest.fn(),
					start: jest.fn(),
					stop: jest.fn(),
					onended: null,
				};
			}
			createBuffer(_c: number, length: number, rate: number) {
				return {
					duration: length / rate,
					getChannelData: () => new Float32Array(length),
				};
			}
		};
		const buf = new ArrayBuffer(8);
		new DataView(buf).setUint32(0, 16000, true);
		invoke.mockImplementation(async (cmd: string) =>
			cmd === 'tts_external_test' ? buf : health(),
		);
		await click(q(m.el, '.vt-test'));
		expect(created).toHaveLength(1);
		expect(q(m.el, '.vt-test-error')).toBeNull();
		delete g.AudioContext;
		m.unmount();
	});

	it.each([
		['http://127.0.0.1:8000/v1', false, false],
		['http://localhost:8000', false, false],
		['http://[::1]:8000', false, false],
		['https://tts.example.com/v1', false, true],
		['http://127.0.0.1:8000', true, true],
		['not a url', false, true],
	])('warning for %s with allowRemote=%s is %s', async (url, remote, shown) => {
		const base = settings('http');
		backend({
			...base,
			http: { ...base.http, baseUrl: url, allowRemote: remote },
		});
		const m = mountDom();
		await flush();
		expect(q(m.el, '.vt-warn') !== null).toBe(shown);
		if (shown)
			expect(q(m.el, '.vt-warn')?.textContent).toContain(
				'Chat text will be sent to this server',
			);
		m.unmount();
	});

	it('shows the warning once the remote box is ticked', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		expect(q(m.el, '.vt-warn')).toBeNull();
		await click(q(m.el, '.vt-remote'));
		expect(q(m.el, '.vt-warn')).not.toBeNull();
		m.unmount();
	});

	it('disables Test voice while the form has unsaved changes and says it uses saved settings', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		expect(q(m.el, '.vt-test-note')?.textContent).toContain(
			'Test uses saved settings',
		);
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(false);
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(true);
		await click(q(m.el, '.vt-save'));
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(false);
		m.unmount();
	});

	it('sends the test phrase, prefilled and editable', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		const phrase = q<HTMLInputElement>(m.el, '.vt-phrase')!;
		expect(phrase.value).toBe('This is a test of the external voice.');
		await click(q(m.el, '.vt-test'));
		expect(invoke).toHaveBeenCalledWith('tts_external_test', {
			text: 'This is a test of the external voice.',
		});
		await type(phrase, 'Custom words.');
		await click(q(m.el, '.vt-test'));
		expect(invoke).toHaveBeenCalledWith('tts_external_test', {
			text: 'Custom words.',
		});
		m.unmount();
	});

	it('limits the timeout input and falls back to 30 when it is empty', async () => {
		backend(settings('command'), { mode: 'command' });
		const m = mountDom();
		await flush();
		const t = q<HTMLInputElement>(m.el, '.vt-timeout')!;
		expect(t.min).toBe('1');
		expect(t.max).toBe('120');
		await type(t, '');
		await click(q(m.el, '.vt-save'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				command: { argv: ['/usr/bin/piper', '--fast'], timeoutSecs: 30 },
			}),
		});
		m.unmount();
	});

	it.each(['0', '121', '2.5'])(
		'blocks saving an invalid timeout %s',
		async (value) => {
			backend(settings('command'), { mode: 'command' });
			const m = mountDom();
			await flush();
			await type(q<HTMLInputElement>(m.el, '.vt-timeout')!, value);
			expect(q(m.el, '.vt-timeout-error')?.textContent).toContain(
				'whole number from 1 to 120',
			);
			expect(q<HTMLButtonElement>(m.el, '.vt-save')?.disabled).toBe(true);
			m.unmount();
		},
	);

	it('trims arguments, drops empty ones and says so', async () => {
		backend(settings('command'), { mode: 'command' });
		const m = mountDom();
		await flush();
		expect(q(m.el, '.vt-empty-note')?.textContent).toContain(
			'Empty arguments are removed',
		);
		await click(q(m.el, '.vt-add'));
		await click(q(m.el, '.vt-add'));
		const args = m.el.querySelectorAll<HTMLInputElement>('.vt-arg');
		await type(args[1], '  --slow  ');
		await type(args[2], '   ');
		await click(q(m.el, '.vt-save'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				command: { argv: ['/usr/bin/piper', '--slow'], timeoutSecs: 20 },
			}),
		});
		m.unmount();
	});

	it('groups the arguments in a fieldset and announces status politely', async () => {
		backend(settings('command'), { mode: 'command' });
		const m = mountDom();
		await flush();
		expect(q(m.el, 'fieldset.vt-argv legend')?.textContent).toBe('Arguments');
		expect(q(m.el, 'fieldset.vt-argv .vt-arg')).not.toBeNull();
		expect(q(m.el, '.vt-status')?.getAttribute('aria-live')).toBe('polite');
		m.unmount();
	});

	it('keeps edits in progress when settings are loaded again', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'typing');
		await externalVoice.load();
		await flush();
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('typing');
		m.unmount();
	});

	it('applies reloaded settings when the form is untouched', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		const next = settings('http');
		next.http.model = 'fresh';
		backend(next);
		await externalVoice.load();
		await flush();
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('fresh');
		m.unmount();
	});

	it('shows the Silero hint inline without fetching anything', async () => {
		backend(settings('http'));
		const m = mountDom();
		await flush();
		expect(q(m.el, '.vt-hint')).toBeNull();
		await click(q(m.el, '.vt-silero'));
		const hintEl = q(m.el, '.vt-hint');
		expect(hintEl?.textContent).toContain('docs/tts-external.md');
		const links = Array.from(hintEl?.querySelectorAll('a') ?? []);
		expect(links.length).toBeGreaterThanOrEqual(2);
		for (const a of links) {
			expect(a.getAttribute('rel')).toBe('noopener noreferrer');
			expect(a.getAttribute('target')).toBe('_blank');
		}
		m.unmount();
	});

	it('fills Silero defaults into the draft without saving', async () => {
		backend(settings('off'), { mode: 'off', configured: false });
		const m = mountDom();
		await flush();
		await click(q(m.el, '.vt-silero'));
		await click(q(m.el, '.vt-silero-fill'));
		expect(q<HTMLSelectElement>(m.el, '.vt-mode')?.value).toBe('http');
		expect(q<HTMLInputElement>(m.el, '.vt-url')?.value).toBe(
			'http://127.0.0.1:8000',
		);
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('v4_ru');
		expect(q<HTMLInputElement>(m.el, '.vt-voice')?.value).toBe('xenia');
		expect(q<HTMLInputElement>(m.el, '.vt-remote')?.checked).toBe(false);
		expect(invoke).not.toHaveBeenCalledWith(
			'tts_settings_set',
			expect.anything(),
		);
		m.unmount();
	});
});

describe('VoiceTab STT models & cloud links', () => {
	const sttModelsList = [
		{
			model: 'tiny',
			label: 'Whisper Tiny (multilingual)',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 103_609_903,
		},
		{
			model: 'base',
			label: 'Whisper Base (multilingual)',
			supported: true,
			installed: true,
			installing: false,
			sizeBytes: 160_609_290,
		},
		{
			model: 'small',
			label: 'Whisper Small (multilingual)',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 375_485_327,
		},
		{
			model: 'medium',
			label: 'Whisper Medium (multilingual)',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 946_072_270,
		},
		{
			model: 'turbo',
			label: 'Whisper large-v3-turbo (multilingual)',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 1_036_613_791,
		},
	];

	const sttDefaultSettings = {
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
			enabled: false,
			baseUrl: '',
			model: 'qwen2.5:7b',
			allowRemote: false,
			resolveCommands: true,
			polishDictation: true,
		},
		hasApiKey: false,
		hasLlmApiKey: false,
	};

	const sttBackend = () => {
		invoke.mockImplementation(
			async (cmd: string, args: { input?: Record<string, unknown> }) => {
				if (cmd === 'tts_settings_get') return settings('off');
				if (cmd === 'tts_external_health')
					return health({ mode: 'off', configured: false });
				if (cmd === 'manager_stt_settings_get') return sttDefaultSettings;
				if (cmd === 'manager_stt_models') return sttModelsList;
				if (cmd === 'manager_stt_settings_set') {
					return {
						...sttDefaultSettings,
						...(args.input ?? {}),
						hasApiKey: false,
					};
				}
				return undefined;
			},
		);
	};

	beforeEach(() => {
		invoke.mockReset();
		listen.mockResolvedValue(() => undefined);
		sttModels.items = [];
		sttModels.loaded = false;
		sttSettings.saveError = null;
	});

	it('lists all 5 Whisper models including medium and large-v3-turbo and saves selection', async () => {
		sttBackend();
		const m = mountDom();
		await flush();
		const select = q<HTMLSelectElement>(m.el, '.vt-stt-model')!;
		const values = Array.from(select.options).map((o) => o.value);
		expect(values).toEqual(['tiny', 'base', 'small', 'medium', 'turbo']);
		expect(select.options[values.indexOf('turbo')].textContent).toContain(
			'large-v3-turbo',
		);

		await type(select, 'turbo');
		await click(q(m.el, '.vt-stt-save'));
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({ localModel: 'turbo' }),
		});
		m.unmount();
	});

	it('triggers download for medium and turbo on-device packs', async () => {
		sttBackend();
		const m = mountDom();
		await flush();
		const mediumBtn = q<HTMLButtonElement>(m.el, '.vt-stt-pack-medium button');
		const turboBtn = q<HTMLButtonElement>(m.el, '.vt-stt-pack-turbo button');
		expect(mediumBtn).not.toBeNull();
		expect(turboBtn).not.toBeNull();
		await click(turboBtn);
		expect(invoke).toHaveBeenCalledWith('manager_stt_install', {
			model: 'turbo',
		});
		m.unmount();
	});

	it('shows compatible server links in cloud STT mode', async () => {
		sttBackend();
		const m = mountDom();
		await flush();
		await type(q<HTMLSelectElement>(m.el, '.vt-stt-engine')!, 'cloud');
		const cloudLinks = q(m.el, '.vt-stt-cloud-links');
		expect(cloudLinks).not.toBeNull();
		const links = Array.from(cloudLinks?.querySelectorAll('a') ?? []);
		expect(links.length).toBeGreaterThanOrEqual(3);
		for (const a of links) {
			expect(a.getAttribute('rel')).toBe('noopener noreferrer');
		}
		m.unmount();
	});
});

describe('VoiceTab on-device packs', () => {
	const MB = 94 * 1024 * 1024;
	const status = (installed: boolean) => ({
		supported: true,
		installed,
		installing: false,
		sizeBytes: MB,
		sampleRate: 22050,
	});
	const packBackend = (installed: { en: boolean; ru: boolean }) => {
		invoke.mockImplementation(
			async (cmd: string, args: { lang?: 'en' | 'ru' }) => {
				if (cmd === 'tts_settings_get') return settings('off');
				if (cmd === 'tts_external_health')
					return health({ mode: 'off', configured: false });
				if (cmd === 'tts_status') return status(installed[args.lang!]);
				return undefined;
			},
		);
	};
	const rowButton = (el: HTMLElement, lang: string, text: string) =>
		Array.from(
			el.querySelectorAll<HTMLButtonElement>(`.vt-pack-${lang} button`),
		).find((b) => b.textContent?.trim() === text);

	beforeEach(() => {
		invoke.mockReset();
		listen.mockResolvedValue(() => undefined);
		for (const p of [voicePacks.en, voicePacks.ru]) {
			p.supported = false;
			p.installed = false;
			p.installing = false;
			p.error = null;
			p.statusRequested = false;
		}
	});

	it('removes an installed Russian voice with tts_remove', async () => {
		packBackend({ en: false, ru: true });
		const m = mountDom();
		await flush();
		await click(rowButton(m.el, 'ru', 'Remove Russian voice') ?? null);
		expect(invoke).toHaveBeenCalledWith('tts_remove', { lang: 'ru' });
		m.unmount();
	});

	it('downloads the English voice with tts_install', async () => {
		packBackend({ en: false, ru: false });
		const m = mountDom();
		await flush();
		await click(
			rowButton(m.el, 'en', 'Download English voice (94 MB)') ?? null,
		);
		expect(invoke).toHaveBeenCalledWith('tts_install', { lang: 'en' });
		m.unmount();
	});

	it('saves custom send phrases and Voice LLM Assistant settings', async () => {
		packBackend({ en: false, ru: false });
		const m = mountDom();
		await flush();
		const sendInput = m.el.querySelector(
			'.vt-stt-send-phrases',
		) as HTMLInputElement;
		sendInput.value = 'погнали, пуляй';
		sendInput.dispatchEvent(new Event('input'));

		const llmToggle = m.el.querySelector('.vt-llm-enabled') as HTMLInputElement;
		llmToggle.checked = true;
		llmToggle.dispatchEvent(new Event('change'));
		await flush();

		const urlInput = m.el.querySelector('.vt-llm-url') as HTMLInputElement;
		urlInput.value = 'http://127.0.0.1:11434/v1';
		urlInput.dispatchEvent(new Event('input'));

		const keyInput = m.el.querySelector('.vt-llm-key') as HTMLInputElement;
		keyInput.value = 'sk-llm-test';
		keyInput.dispatchEvent(new Event('input'));

		await click(m.el.querySelector('.vt-stt-save') as HTMLElement);
		await flush();
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({
				sendPhrases: 'погнали, пуляй',
				llmApiKey: 'sk-llm-test',
				llm: expect.objectContaining({
					enabled: true,
					baseUrl: 'http://127.0.0.1:11434/v1',
					model: 'qwen2.5:7b',
				}),
			}),
		});
		m.unmount();
	});

	it('enumerates audio input devices, refreshes on devicechange, and persists inputDeviceId', async () => {
		packBackend({ en: false, ru: false });
		const originalMediaDevices = navigator.mediaDevices;
		const deviceChangeListeners: Array<() => void> = [];
		const triggerDeviceChange = () => {
			deviceChangeListeners.forEach((cb) => cb());
		};
		const devicesList: MediaDeviceInfo[] = [
			{
				deviceId: 'default',
				kind: 'audioinput',
				label: 'Default',
				groupId: 'g1',
				toJSON: () => ({}),
			},
			{
				deviceId: 'mic-usb-1',
				kind: 'audioinput',
				label: 'USB Podcast Mic',
				groupId: 'g2',
				toJSON: () => ({}),
			},
		];
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: {
				enumerateDevices: jest.fn(async () => devicesList),
				addEventListener: jest.fn((ev: string, cb: () => void) => {
					if (ev === 'devicechange') deviceChangeListeners.push(cb);
				}),
				removeEventListener: jest.fn(),
			},
		});

		const m = mountDom();
		await flush();

		const select = m.el.querySelector('.vt-stt-device') as HTMLSelectElement;
		expect(select).not.toBeNull();
		expect(Array.from(select.options).map((o) => o.value)).toEqual([
			'',
			'mic-usb-1',
		]);

		// Simulate hot-plugging a second mic
		devicesList.push({
			deviceId: 'mic-bt-2',
			kind: 'audioinput',
			label: 'AirPods Pro',
			groupId: 'g3',
			toJSON: () => ({}),
		});
		triggerDeviceChange();
		await flush();
		expect(Array.from(select.options).map((o) => o.value)).toEqual([
			'',
			'mic-usb-1',
			'mic-bt-2',
		]);

		select.value = 'mic-bt-2';
		select.dispatchEvent(new Event('change'));
		await click(m.el.querySelector('.vt-stt-save') as HTMLElement);
		await flush();
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({
				inputDeviceId: 'mic-bt-2',
			}),
		});

		m.unmount();
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: originalMediaDevices,
		});
	});

	it('defines dark-mode input/select/textarea/placeholder contrast rules in manager.css (TM-1196)', () => {
		const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');
		expect(css).toContain('color-scheme: dark;');
		expect(css).toMatch(
			/html\.dark \.manager input:not\(\[type='checkbox'\]\):not\(\[type='radio'\]\)/,
		);
		expect(css).toMatch(/html\.dark \.manager select/);
		expect(css).toMatch(/html\.dark \.manager textarea/);
		expect(css).toMatch(/\.manager input::placeholder/);
		expect(css).toContain('background: var(--sunken);');
		expect(css).toContain('color: var(--ink);');
		expect(css).toContain('color: var(--muted);');
	});
});
