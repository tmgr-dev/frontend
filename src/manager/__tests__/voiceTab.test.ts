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
import { defaultSttSettings, sttSettings } from '../stt/talkMode';
import { externalVoice } from '../tts/externalVoice';
import { voicePacks } from '../tts/voicePack';

jest.setTimeout(30000);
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

const mountReadAloud = () => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({
		render: () => h(load('VoiceReadAloudSection')),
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

const segment = (el: HTMLElement, text: string) =>
	Array.from(el.querySelectorAll<HTMLButtonElement>('.vs-seg-btn')).find(
		(b) => b.textContent?.trim() === text,
	)!;

const mountWith = async (
	initial: ReturnType<typeof settings>,
	over: Record<string, unknown> = {},
) => {
	backend(initial, over);
	await externalVoice.load();
	const m = mountReadAloud();
	await flush();
	return m;
};

describe('VoiceReadAloudSection external voice', () => {
	beforeEach(() => {
		invoke.mockReset();
		externalVoice.saveError = null;
		externalVoice.testError = null;
		externalVoice.testing = false;
		externalVoice.health = null;
	});

	it('shows no fields when the mode is off', async () => {
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		expect(segment(m.el, 'Off').classList.contains('on')).toBe(true);
		expect(q(m.el, '.vt-url')).toBeNull();
		expect(q(m.el, '.vt-arg')).toBeNull();
		expect(q(m.el, '.vt-test')).toBeNull();
		m.unmount();
	});

	it('shows the server fields in http mode without the warning for a loopback server', async () => {
		const m = await mountWith(settings('http'));
		expect(segment(m.el, 'Server').classList.contains('on')).toBe(true);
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
		const m = await mountWith(settings('command'), { mode: 'command' });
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

	it('adds and removes arguments and applies them as an array', async () => {
		const m = await mountWith(settings('command'), { mode: 'command' });
		await click(q(m.el, '.vt-add'));
		const args = m.el.querySelectorAll<HTMLInputElement>('.vt-arg');
		await type(args[2], '--out');
		await click(m.el.querySelectorAll('.vt-remove')[1]);
		await click(q(m.el, '.vs-apply-btn'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				mode: 'command',
				command: { argv: ['/usr/bin/piper', '--out'], timeoutSecs: 20 },
			}),
		});
		m.unmount();
	});

	it('applies the edited server settings with one save', async () => {
		const m = await mountWith(settings('http'));
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		await click(q(m.el, '.vt-remote'));
		await click(q(m.el, '.vs-apply-btn'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				mode: 'http',
				http: expect.objectContaining({ model: 'other', allowRemote: true }),
			}),
		});
		expect(
			invoke.mock.calls.filter(([c]) => c === 'tts_settings_set'),
		).toHaveLength(1);
		m.unmount();
	});

	it('switching the mode reveals the matching fields', async () => {
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		await click(segment(m.el, 'Server'));
		expect(q(m.el, '.vt-url')).not.toBeNull();
		await click(segment(m.el, 'Command'));
		expect(q(m.el, '.vt-url')).toBeNull();
		expect(q(m.el, '.vt-add')).not.toBeNull();
		m.unmount();
	});

	it('mode changes stay in the draft until applied', async () => {
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		await click(segment(m.el, 'Server'));
		expect(invoke).not.toHaveBeenCalledWith(
			'tts_settings_set',
			expect.anything(),
		);
		expect(q(m.el, '.vs-apply-btn')).not.toBeNull();
		m.unmount();
	});

	it('shows nothing when the native confirmation is cancelled', async () => {
		const m = await mountWith(settings('http'));
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'tts_settings_set') throw 'cancelled';
			return health();
		});
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		await click(q(m.el, '.vs-apply-btn'));
		expect(q(m.el, '.vs-error')).toBeNull();
		m.unmount();
	});

	it('shows a save error next to Apply', async () => {
		const m = await mountWith(settings('http'));
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'tts_settings_set') throw 'invalid base url';
			return health();
		});
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		await click(q(m.el, '.vs-apply-btn'));
		expect(q(m.el, '.vs-error')?.textContent).toContain('invalid base url');
		m.unmount();
	});

	it('Test voice shows the backend error and the refreshed last error', async () => {
		const m = await mountWith(settings('http'));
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
		const m = await mountWith(settings('http'));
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
		const m = await mountWith({
			...base,
			http: { ...base.http, baseUrl: url, allowRemote: remote },
		});
		expect(q(m.el, '.vt-warn') !== null).toBe(shown);
		if (shown)
			expect(q(m.el, '.vt-warn')?.textContent).toContain(
				'Chat text will be sent to this server',
			);
		m.unmount();
	});

	it('shows the warning once the remote box is ticked', async () => {
		const m = await mountWith(settings('http'));
		expect(q(m.el, '.vt-warn')).toBeNull();
		await click(q(m.el, '.vt-remote'));
		expect(q(m.el, '.vt-warn')).not.toBeNull();
		m.unmount();
	});

	it('blocks Apply for a remote server until allow remote is ticked', async () => {
		const base = settings('http');
		const m = await mountWith({
			...base,
			http: { ...base.http, baseUrl: 'https://tts.example.com/v1' },
		});
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		expect(q<HTMLButtonElement>(m.el, '.vs-apply-btn')?.disabled).toBe(true);
		await click(q(m.el, '.vt-remote'));
		expect(q<HTMLButtonElement>(m.el, '.vs-apply-btn')?.disabled).toBe(false);
		m.unmount();
	});

	it('disables Test voice while the form has unsaved changes and says it uses saved settings', async () => {
		const m = await mountWith(settings('http'));
		expect(q(m.el, '.vt-test-note')?.textContent).toContain(
			'Test uses saved settings',
		);
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(false);
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'other');
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(true);
		expect(q(m.el, '.vt-test-note')?.textContent).toContain(
			'Apply your changes first',
		);
		await click(q(m.el, '.vs-apply-btn'));
		expect(q<HTMLButtonElement>(m.el, '.vt-test')?.disabled).toBe(false);
		m.unmount();
	});

	it('sends the test phrase, prefilled and editable', async () => {
		const m = await mountWith(settings('http'));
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
		const m = await mountWith(settings('command'), { mode: 'command' });
		const t = q<HTMLInputElement>(m.el, '.vt-timeout')!;
		expect(t.min).toBe('1');
		expect(t.max).toBe('120');
		await type(t, '');
		await click(q(m.el, '.vs-apply-btn'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				command: { argv: ['/usr/bin/piper', '--fast'], timeoutSecs: 30 },
			}),
		});
		m.unmount();
	});

	it.each(['0', '121', '2.5'])(
		'blocks applying an invalid timeout %s',
		async (value) => {
			const m = await mountWith(settings('command'), { mode: 'command' });
			await type(q<HTMLInputElement>(m.el, '.vt-timeout')!, value);
			expect(q(m.el, '.vt-timeout-error')?.textContent).toContain(
				'whole number from 1 to 120',
			);
			expect(q<HTMLButtonElement>(m.el, '.vs-apply-btn')?.disabled).toBe(true);
			m.unmount();
		},
	);

	it('trims arguments, drops empty ones and says so', async () => {
		const m = await mountWith(settings('command'), { mode: 'command' });
		expect(q(m.el, '.vt-empty-note')?.textContent).toContain(
			'Empty arguments are removed',
		);
		await click(q(m.el, '.vt-add'));
		await click(q(m.el, '.vt-add'));
		const args = m.el.querySelectorAll<HTMLInputElement>('.vt-arg');
		await type(args[1], '  --slow  ');
		await type(args[2], '   ');
		await click(q(m.el, '.vs-apply-btn'));
		expect(invoke).toHaveBeenCalledWith('tts_settings_set', {
			settings: expect.objectContaining({
				command: { argv: ['/usr/bin/piper', '--slow'], timeoutSecs: 20 },
			}),
		});
		m.unmount();
	});

	it('groups the arguments in a fieldset and announces status politely', async () => {
		const m = await mountWith(settings('command'), { mode: 'command' });
		expect(q(m.el, 'fieldset.vt-argv legend')?.textContent).toBe('Arguments');
		expect(q(m.el, 'fieldset.vt-argv .vt-arg')).not.toBeNull();
		expect(q(m.el, '.vt-status')?.getAttribute('aria-live')).toBe('polite');
		m.unmount();
	});

	it('keeps edits in progress when settings are loaded again', async () => {
		const m = await mountWith(settings('http'));
		await type(q<HTMLInputElement>(m.el, '.vt-model')!, 'typing');
		await externalVoice.load();
		await flush();
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('typing');
		m.unmount();
	});

	it('applies reloaded settings when the form is untouched', async () => {
		const m = await mountWith(settings('http'));
		const next = settings('http');
		next.http.model = 'fresh';
		backend(next);
		await externalVoice.load();
		await flush();
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('fresh');
		m.unmount();
	});

	it('keeps the Silero guide with its links and copy command', async () => {
		const m = await mountWith(settings('http'));
		const guide = q(m.el, '.vt-silero-wrap');
		const links = Array.from(guide?.querySelectorAll('a') ?? []);
		expect(links.length).toBeGreaterThanOrEqual(2);
		for (const a of links) {
			expect(a.getAttribute('rel')).toBe('noopener noreferrer');
			expect(a.getAttribute('target')).toBe('_blank');
		}
		expect(guide?.textContent).toContain('docs/tts-external.md');
		expect(q(guide as HTMLElement, '.vt-silero-copy')).not.toBeNull();
		m.unmount();
	});

	it('fills Silero defaults into the draft without saving', async () => {
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		await click(q(m.el, '.vt-silero-fill'));
		expect(segment(m.el, 'Server').classList.contains('on')).toBe(true);
		expect(q<HTMLInputElement>(m.el, '.vt-url')?.value).toBe(
			'http://127.0.0.1:8000',
		);
		expect(q<HTMLInputElement>(m.el, '.vt-model')?.value).toBe('v4_ru');
		expect(q<HTMLInputElement>(m.el, '.vt-voice')?.value).toBe('xenia');
		expect(q<HTMLInputElement>(m.el, '.vt-remote')?.checked).toBe(false);
		expect(q(m.el, '.vs-apply-btn')).not.toBeNull();
		expect(invoke).not.toHaveBeenCalledWith(
			'tts_settings_set',
			expect.anything(),
		);
		m.unmount();
	});
});

describe('VoiceReadAloudSection on-device voices', () => {
	const MB = 94 * 1024 * 1024;
	const resetPacks = () => {
		for (const p of [voicePacks.en, voicePacks.ru]) {
			p.supported = false;
			p.installed = false;
			p.installing = false;
			p.error = null;
			p.sizeBytes = MB;
		}
		voicePacks.en.supported = true;
		voicePacks.ru.supported = true;
	};
	const rowButton = (el: HTMLElement, lang: string, text: string) =>
		Array.from(
			el.querySelectorAll<HTMLButtonElement>(`.vt-pack-${lang} button`),
		).find((b) => b.textContent?.trim() === text);

	beforeEach(() => {
		invoke.mockReset();
		listen.mockResolvedValue(() => undefined);
		resetPacks();
	});

	it('removes an installed Russian voice with tts_remove', async () => {
		voicePacks.ru.installed = true;
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		await click(rowButton(m.el, 'ru', 'Remove Russian voice') ?? null);
		expect(invoke).toHaveBeenCalledWith('tts_remove', { lang: 'ru' });
		m.unmount();
	});

	it('downloads the English voice with tts_install', async () => {
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		await click(
			rowButton(m.el, 'en', 'Download English voice (94 MB)') ?? null,
		);
		expect(invoke).toHaveBeenCalledWith('tts_install', { lang: 'en' });
		m.unmount();
	});

	it('hides the block when no voice pack is supported', async () => {
		resetPacks();
		voicePacks.en.supported = false;
		voicePacks.ru.supported = false;
		const m = await mountWith(settings('off'), {
			mode: 'off',
			configured: false,
		});
		expect(q(m.el, '.vs-mrow')).toBeNull();
		m.unmount();
	});
});

describe('VoiceReadAloudSection auto-read', () => {
	it('saves the auto-read switch once and reverts it when the save fails', async () => {
		const view = {
			...defaultSttSettings(),
			hasApiKey: false,
			hasLlmApiKey: false,
		};
		invoke.mockReset();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_settings_get') return view;
			if (cmd === 'manager_stt_settings_set') throw 'disk full';
			if (cmd === 'tts_settings_get') return settings('off');
			if (cmd === 'tts_external_health') return health({ mode: 'off' });
			return undefined;
		});
		await sttSettings.load();
		await externalVoice.load();
		const m = mountReadAloud();
		await flush();
		const input = q<HTMLInputElement>(m.el, '.vt-stt-autoread input')!;
		input.click();
		await flush();
		expect(invoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({ autoReadReplies: true }),
		});
		expect(input.checked).toBe(false);
		expect(q(m.el, '.vs-error')?.textContent).toContain('disk full');
		m.unmount();
	});
});

describe('VoiceReadAloudSection styles', () => {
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
