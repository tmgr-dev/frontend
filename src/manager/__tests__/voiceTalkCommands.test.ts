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
import { talkV4 } from '../stt/talkV4Settings';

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

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };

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

let saved: Record<string, unknown>;

const sttBackend = (fail?: string) => {
	saved = { ...defaultSttSettings() };
	invoke.mockImplementation(async (cmd: string, args: { input?: object }) => {
		if (cmd === 'manager_stt_settings_get')
			return { ...saved, hasApiKey: false, hasLlmApiKey: false };
		if (cmd === 'manager_stt_settings_set') {
			if (fail) throw fail;
			saved = { ...defaultSttSettings(), ...args.input };
			return { ...saved, hasApiKey: false, hasLlmApiKey: false };
		}
		return undefined;
	});
};

const mountSection = async (
	name: 'VoiceTalkSection' | 'VoiceCommandsSection',
) => {
	await sttSettings.load();
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(load(name)) }).use(i18n);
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

const segment = (el: HTMLElement, text: string) =>
	Array.from(el.querySelectorAll<HTMLButtonElement>('.vs-seg-btn')).find(
		(b) => b.textContent?.trim() === text,
	)!;

const setsCalled = () =>
	invoke.mock.calls.filter(([c]) => c === 'manager_stt_settings_set');

const inputs = (el: HTMLElement, sel: string) =>
	el.querySelector<HTMLInputElement>(sel)!;

describe('VoiceTalkSection', () => {
	beforeEach(() => {
		invoke.mockReset();
		sttBackend();
	});

	afterEach(() => {
		jest.restoreAllMocks();
	});

	it('sends the hands-free mode as one patch', async () => {
		const m = await mountSection('VoiceTalkSection');
		await click(segment(m.el, 'Auto-send 1.8 s'));
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ sendMode: 'auto' }),
		});
		expect(segment(m.el, 'Auto-send 1.8 s').classList.contains('on')).toBe(
			true,
		);
		m.unmount();
	});

	it('sends the push-to-talk key as one patch', async () => {
		const m = await mountSection('VoiceTalkSection');
		await click(segment(m.el, 'F9'));
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ pttHotkey: 'F9' }),
		});
		m.unmount();
	});

	it('reverts the mode when the save fails', async () => {
		sttBackend('disk full');
		const m = await mountSection('VoiceTalkSection');
		await click(segment(m.el, 'Auto-send 1.8 s'));
		expect(segment(m.el, 'Confirm by voice').classList.contains('on')).toBe(
			true,
		);
		expect(q(m.el, '.vs-error')?.textContent).toContain('disk full');
		m.unmount();
	});

	it('updates the confirmation delay once and keeps it in the talk settings', async () => {
		const spy = jest.spyOn(talkV4, 'update');
		const m = await mountSection('VoiceTalkSection');
		const select = q<HTMLSelectElement>(m.el, '.vt-confirm-delay')!;
		select.value = '5000';
		select.dispatchEvent(new Event('change'));
		await flush();
		expect(spy).toHaveBeenCalledTimes(1);
		expect(spy).toHaveBeenCalledWith({ confirmDelayMs: 5000 });
		expect(setsCalled()).toHaveLength(0);
		m.unmount();
	});

	it.each([
		['vt-rescue', 'standbyRescue'],
		['vt-thud', 'standbyThud'],
		['vt-barge', 'bargeIn'],
	])('toggles %s with one talk update', async (cls, key) => {
		const spy = jest.spyOn(talkV4, 'update');
		const m = await mountSection('VoiceTalkSection');
		const input = inputs(m.el, `.${cls} input`);
		const before = input.checked;
		await click(input);
		expect(spy).toHaveBeenCalledTimes(1);
		expect(spy).toHaveBeenCalledWith({ [key]: !before });
		m.unmount();
	});

	it('clamps the walk idle minutes to the 5 to 30 range with one update', async () => {
		const spy = jest.spyOn(talkV4, 'update');
		const m = await mountSection('VoiceTalkSection');
		const input = inputs(m.el, '.vt-walk-idle');
		input.value = '50';
		input.dispatchEvent(new Event('change'));
		await flush();
		expect(spy).toHaveBeenCalledTimes(1);
		expect(spy).toHaveBeenCalledWith({ walkIdleMinutes: 50 });
		expect(input.value).toBe('30');
		m.unmount();
	});
});

describe('VoiceCommandsSection', () => {
	beforeEach(() => {
		invoke.mockReset();
		sttBackend();
	});

	afterEach(() => {
		jest.restoreAllMocks();
	});

	it('saves a phrase list once on blur', async () => {
		const m = await mountSection('VoiceCommandsSection');
		const wake = inputs(m.el, '.vt-stt-wake');
		await type(wake, 'hey bro, back to work');
		wake.dispatchEvent(new Event('blur'));
		await flush();
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ wakePhrases: 'hey bro, back to work' }),
		});
		wake.dispatchEvent(new Event('blur'));
		await flush();
		expect(setsCalled()).toHaveLength(1);
		m.unmount();
	});

	it('saves a phrase list on Enter', async () => {
		const m = await mountSection('VoiceCommandsSection');
		const send = inputs(m.el, '.vt-stt-send-phrases');
		await type(send, 'fire');
		send.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
		await flush();
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ sendPhrases: 'fire' }),
		});
		m.unmount();
	});

	it('shows the focus phrases only while background focus is on', async () => {
		const m = await mountSection('VoiceCommandsSection');
		expect(q(m.el, '.vt-stt-focus-phrases')).toBeNull();
		await click(inputs(m.el, '.vt-stt-bg-focus input'));
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ allowBackgroundFocus: true }),
		});
		expect(q(m.el, '.vt-stt-focus-phrases')).not.toBeNull();
		m.unmount();
	});

	it('does not save focus phrases on blur while background focus is off', async () => {
		const m = await mountSection('VoiceCommandsSection');
		const wake = inputs(m.el, '.vt-stt-wake');
		await type(wake, 'hey');
		wake.dispatchEvent(new Event('blur'));
		await flush();
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ wakePhrases: 'hey', focusPhrases: '' }),
		});
		m.unmount();
	});

	it('flushes an unsaved phrase when the section unmounts', async () => {
		const m = await mountSection('VoiceCommandsSection');
		await type(inputs(m.el, '.vt-stt-sleep'), 'take a break');
		m.unmount();
		await flush();
		expect(setsCalled()).toHaveLength(1);
		expect(setsCalled()[0][1]).toEqual({
			input: expect.objectContaining({ sleepPhrases: 'take a break' }),
		});
	});

	it('restores a rejected phrase and shows the error', async () => {
		sttBackend('bad phrase');
		const m = await mountSection('VoiceCommandsSection');
		const wake = inputs(m.el, '.vt-stt-wake');
		await type(wake, 'nope');
		wake.dispatchEvent(new Event('blur'));
		await flush();
		expect(wake.value).toBe('');
		expect(q(m.el, '.vs-error')?.textContent).toContain('bad phrase');
		m.unmount();
	});

	it('keeps the built-in phrases behind a disclosure', async () => {
		const m = await mountSection('VoiceCommandsSection');
		const details = q(m.el, 'details.vs-more');
		expect(details).not.toBeNull();
		expect(details?.querySelector('.vt-stt-wake-hint')?.textContent).toContain(
			'Built-in sleep',
		);
		m.unmount();
	});
});
