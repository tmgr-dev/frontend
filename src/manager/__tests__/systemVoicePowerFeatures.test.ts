/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import { defaultSystemVoiceSettings, systemVoice } from '../stt/systemVoice';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../../utils/desktop', () => ({
	isDesktopApp: jest.fn(() => true),
	desktopPlatform: jest.fn(() => 'macos'),
}));

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };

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

const loadComponent = (): Component => {
	const filename = join(
		__dirname,
		'..',
		'components',
		'SystemVoicePowerFeatures.vue',
	);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'SystemVoicePowerFeatures' });
	const scriptExports = run(toCjs(script.content), (id) => {
		if (id === '../../utils/desktop') return require('../../utils/desktop');
		if (id === '../stt/systemVoice') return require('../stt/systemVoice');
		return require(id);
	});
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'SystemVoicePowerFeatures',
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), require);
	comp.render = tplExports.render;
	return comp;
};

const flush = async () => {
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

const mountComponent = async (locale: 'en' | 'ru' = 'en') => {
	const Comp = loadComponent();
	const i18n = createI18n({
		legacy: true,
		locale,
		messages: {
			en: { manager: enManager },
			ru: { manager: ruManager },
		},
	});
	const root = document.createElement('div');
	document.body.appendChild(root);
	const app = createApp({ render: () => h(Comp) });
	app.use(i18n);
	app.mount(root);
	await flush();
	return {
		root,
		unmount: () => {
			app.unmount();
			root.remove();
		},
	};
};

describe('SystemVoicePowerFeatures.vue', () => {
	beforeEach(() => {
		invoke.mockReset();
		systemVoice.update(defaultSystemVoiceSettings());
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'system_voice_status') return { supported: true };
			if (cmd === 'system_voice_apply') return { supported: true };
			return undefined;
		});
	});

	it('renders dictionary, replacements, built-in modes, and selected-text rewrite toggle', async () => {
		const { root, unmount } = await mountComponent('en');
		expect(root.querySelector('.svpf')).not.toBeNull();
		expect(root.querySelectorAll('.svpf-mode-card')).toHaveLength(4);
		expect(
			(root.querySelector('.svpf-auto-modes') as HTMLInputElement).checked,
		).toBe(true);
		expect(
			(root.querySelector('.svpf-selected-rewrite') as HTMLInputElement)
				.checked,
		).toBe(true);
		unmount();
	});

	it('adds and removes dictionary terms and syncs via system_voice_apply', async () => {
		const { root, unmount } = await mountComponent('en');
		const input = root.querySelector('.svpf-term-input') as HTMLInputElement;
		input.value = 'TMGR, Hetzner';
		input.dispatchEvent(new Event('input'));
		await nextTick();
		(root.querySelector('.svpf-term-add') as HTMLButtonElement).click();
		await flush();

		expect(systemVoice.settings.dictionaryTerms).toEqual(['TMGR', 'Hetzner']);
		expect(root.querySelectorAll('.svpf-chip')).toHaveLength(2);
		expect(invoke).toHaveBeenCalledWith(
			'system_voice_apply',
			expect.objectContaining({
				settings: expect.objectContaining({
					dictionaryTerms: ['TMGR', 'Hetzner'],
				}),
			}),
		);

		(root.querySelector('.svpf-chip-rm') as HTMLButtonElement).click();
		await flush();
		expect(systemVoice.settings.dictionaryTerms).toEqual(['Hetzner']);
		unmount();
	});

	it('adds and removes replacement rules and toggles power flags', async () => {
		const { root, unmount } = await mountComponent('ru');
		const fromInput = root.querySelector('.svpf-rep-from') as HTMLInputElement;
		const toInput = root.querySelector('.svpf-rep-to') as HTMLInputElement;
		fromInput.value = 'манул';
		fromInput.dispatchEvent(new Event('input'));
		toInput.value = 'Manul';
		toInput.dispatchEvent(new Event('input'));
		await nextTick();
		(root.querySelector('.svpf-rep-add') as HTMLButtonElement).click();
		await flush();

		expect(systemVoice.settings.replacements).toEqual([
			{ from: 'манул', to: 'Manul' },
		]);
		expect(root.querySelectorAll('.svpf-rep-row')).toHaveLength(1);

		const rewriteCheckbox = root.querySelector(
			'.svpf-selected-rewrite',
		) as HTMLInputElement;
		rewriteCheckbox.checked = false;
		rewriteCheckbox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.selectedTextRewriteEnabled).toBe(false);

		(root.querySelector('.svpf-rep-rm') as HTMLButtonElement).click();
		await flush();
		expect(systemVoice.settings.replacements).toEqual([]);
		unmount();
	});

	it('adds and removes voice snippets, toggles filler/self-correction, sets translation lang, and saves custom mode prompt', async () => {
		const { root, unmount } = await mountComponent('en');

		const triggerInput = root.querySelector(
			'.svpf-snippet-trigger',
		) as HTMLInputElement;
		const contentInput = root.querySelector(
			'.svpf-snippet-content',
		) as HTMLTextAreaElement;
		triggerInput.value = 'my calendar';
		triggerInput.dispatchEvent(new Event('input'));
		contentInput.value = 'https://cal.example.com/me\nMon-Fri';
		contentInput.dispatchEvent(new Event('input'));
		await nextTick();
		(root.querySelector('.svpf-snippet-add') as HTMLButtonElement).click();
		await flush();

		expect(systemVoice.settings.snippets).toEqual([
			{
				trigger: 'my calendar',
				content: 'https://cal.example.com/me\nMon-Fri',
			},
		]);
		expect(root.querySelectorAll('.svpf-snippet-row')).toHaveLength(1);

		const fillerCheckbox = root.querySelector(
			'.svpf-filler-cleanup',
		) as HTMLInputElement;
		expect(fillerCheckbox.checked).toBe(true);
		fillerCheckbox.checked = false;
		fillerCheckbox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.fillerCleanupEnabled).toBe(false);

		const selfCorrCheckbox = root.querySelector(
			'.svpf-self-correction',
		) as HTMLInputElement;
		expect(selfCorrCheckbox.checked).toBe(true);
		selfCorrCheckbox.checked = false;
		selfCorrCheckbox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.selfCorrectionEnabled).toBe(false);

		const translateSelect = root.querySelector(
			'.svpf-translate-lang',
		) as HTMLSelectElement;
		translateSelect.value = 'pl';
		translateSelect.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.translateTargetLang).toBe('pl');

		const chatPrompt = root.querySelector(
			'textarea[data-mode-prompt="chat"]',
		) as HTMLTextAreaElement;
		chatPrompt.value = 'Keep chat messages short.';
		chatPrompt.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.customModePrompts).toEqual({
			chat: 'Keep chat messages short.',
		});

		(root.querySelector('.svpf-snippet-rm') as HTMLButtonElement).click();
		await flush();
		expect(systemVoice.settings.snippets).toEqual([]);
		unmount();
	});

	it('stays hidden when system voice is unsupported', async () => {
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'system_voice_status') return { supported: false };
			return undefined;
		});
		const { root, unmount } = await mountComponent('en');
		expect(root.querySelector('.svpf')).toBeNull();
		unmount();
	});
});
