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
import { localLlm } from '../stt/localLlm';
import {
	defaultSystemVoiceSettings,
	SYSTEM_VOICE_STATE_EVENT,
	SYSTEM_VOICE_WIZARD_COMPLETED_KEY,
	systemVoice,
	type SystemVoiceStatus,
} from '../stt/systemVoice';
import { sttDenoiser, sttModels, sttSettings } from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../../utils/desktop', () => ({
	isDesktopApp: jest.fn(() => true),
	desktopPlatform: jest.fn(() => 'macos'),
	isMacLike: jest.fn(() => true),
	supportsScreenCapture: jest.fn(() => true),
	supportsSelectionCapture: jest.fn(() => true),
}));

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };
const { listen } = require('@tauri-apps/api/event') as { listen: jest.Mock };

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

const loadSfc = (
	name: string,
	extraResolve?: (id: string) => unknown,
): Record<string, unknown> => {
	const filename = join(__dirname, '..', 'components', `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), (id) => {
		if (extraResolve) {
			const resolved = extraResolve(id);
			if (resolved !== undefined) return resolved;
		}
		if (id === '../../utils/desktop') return require('../../utils/desktop');
		if (id === '../../utils/desktopShortcuts')
			return require('../../utils/desktopShortcuts');
		if (id === '../stt/systemVoice') return require('../stt/systemVoice');
		if (id === '../stt/talkMode') return require('../stt/talkMode');
		return require(id);
	});
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), require);
	comp.render = tplExports.render;
	return scriptExports;
};

const flush = async () => {
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

const makeStatus = (
	overrides: Partial<SystemVoiceStatus> = {},
): SystemVoiceStatus => ({
	supported: true,
	state: 'idle',
	mic: 'granted',
	accessibility: true,
	hotkeyOk: true,
	hotkeyError: null,
	lastError: null,
	lastCommand: null,
	engineReady: true,
	...overrides,
});

const mountWizard = async (options?: {
	locale?: 'en' | 'ru';
	status?: SystemVoiceStatus | null;
	onClose?: () => void;
	onComplete?: () => void;
}) => {
	const wizardExports = loadSfc('SystemVoiceWizard');
	const Comp = wizardExports.default as Component;
	const i18n = createI18n({
		legacy: true,
		locale: options?.locale ?? 'en',
		messages: {
			en: { manager: enManager },
			ru: { manager: ruManager },
		},
	});
	const root = document.createElement('div');
	document.body.appendChild(root);
	const app = createApp({
		render: () =>
			h(Comp, {
				status: options?.status ?? null,
				onClose: options?.onClose,
				onComplete: options?.onComplete,
			}),
	});
	app.use(i18n);
	app.mount(root);
	await flush();
	return {
		root,
		completedKey: SYSTEM_VOICE_WIZARD_COMPLETED_KEY,
		unmount: () => {
			app.unmount();
			root.remove();
		},
	};
};

const mountCard = async (locale: 'en' | 'ru' = 'en') => {
	const wizardExports = loadSfc('SystemVoiceWizard');
	const cardExports = loadSfc('SystemVoiceCard', (id) =>
		id === './SystemVoiceWizard.vue' ? wizardExports : undefined,
	);
	const Comp = cardExports.default as Component;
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

describe('SystemVoiceWizard.vue', () => {
	let listeners: Record<string, (event: { payload: unknown }) => void>;

	beforeEach(() => {
		localStorage.clear();
		invoke.mockReset();
		listen.mockReset();
		listeners = {};
		listen.mockImplementation(
			async (event: string, cb: (e: { payload: unknown }) => void) => {
				listeners[event] = cb;
				return () => {
					delete listeners[event];
				};
			},
		);
		systemVoice.update(defaultSystemVoiceSettings());
		sttModels.items = [];
		sttDenoiser.info = {
			model: 'dpdfnet-baseline',
			label: 'DPDFNet',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 2_936_012,
			progress: 0,
			error: null,
		};
		jest.spyOn(sttSettings, 'patch').mockResolvedValue(true);

		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'system_voice_status') return makeStatus();
			if (cmd === 'system_voice_apply') return makeStatus();
			if (cmd === 'system_voice_input_devices') return [];
			if (cmd === 'manager_stt_models') {
				return [
					{
						model: 'gigaam',
						label: 'GigaAM v4',
						supported: true,
						installed: false,
						installing: false,
						sizeBytes: 247_400_177,
					},
				];
			}
			if (cmd === 'manager_stt_denoiser_status') {
				return {
					model: 'dpdfnet-baseline',
					label: 'DPDFNet',
					supported: true,
					installed: false,
					installing: false,
					sizeBytes: 2_936_012,
				};
			}
			if (cmd === 'tts_settings_get') {
				return {
					mode: 'off',
					http: { baseUrl: '', model: '', voice: '', allowRemote: false },
					command: { argv: [], timeoutSecs: 20 },
				};
			}
			if (cmd === 'tts_external_health') {
				return {
					configured: false,
					mode: 'off',
					healthy: true,
					lastError: null,
				};
			}
			return undefined;
		});
	});

	afterEach(() => {
		jest.restoreAllMocks();
	});

	it('gates Step 1 Next until Microphone and Accessibility are granted, and allows Grant + Skip', async () => {
		let currentStatus = makeStatus({
			mic: 'undetermined',
			accessibility: false,
		});
		invoke.mockImplementation(async (cmd: string, args?: { kind?: string }) => {
			if (cmd === 'system_voice_status') return currentStatus;
			if (cmd === 'system_voice_request_permission') {
				if (args?.kind === 'microphone') {
					currentStatus = { ...currentStatus, mic: 'granted' };
				}
				if (args?.kind === 'accessibility') {
					currentStatus = { ...currentStatus, accessibility: true };
				}
				return undefined;
			}
			if (cmd === 'manager_stt_models') return [];
			if (cmd === 'manager_stt_denoiser_status') {
				return {
					model: 'dpdfnet-baseline',
					label: 'DPDFNet',
					supported: true,
					installed: false,
					installing: false,
					sizeBytes: 2_936_012,
				};
			}
			if (cmd === 'tts_settings_get') {
				return {
					mode: 'off',
					http: { baseUrl: '', model: '', voice: '', allowRemote: false },
					command: { argv: [], timeoutSecs: 20 },
				};
			}
			if (cmd === 'tts_external_health') {
				return {
					configured: false,
					mode: 'off',
					healthy: true,
					lastError: null,
				};
			}
			return undefined;
		});

		const { root, unmount } = await mountWizard({ status: currentStatus });
		const nextBtn = () => root.querySelector('.svw-next') as HTMLButtonElement;

		expect(root.querySelector('.svw-step-1')).not.toBeNull();
		expect(nextBtn().disabled).toBe(true);
		expect(root.querySelector('.svw-skip')).not.toBeNull();
		expect(root.querySelector('.svw-ax-add-hint')?.textContent).toContain(
			'/Applications/TMGR.app',
		);

		(root.querySelector('.svw-grant-mic') as HTMLButtonElement).click();
		await flush();
		expect(invoke).toHaveBeenCalledWith('system_voice_request_permission', {
			kind: 'microphone',
		});
		expect(nextBtn().disabled).toBe(true);

		(root.querySelector('.svw-grant-ax') as HTMLButtonElement).click();
		await flush();
		expect(invoke).toHaveBeenCalledWith('system_voice_request_permission', {
			kind: 'accessibility',
		});
		expect(nextBtn().disabled).toBe(false);
		expect(root.querySelector('.svw-ready-note')).not.toBeNull();

		nextBtn().click();
		await flush();
		expect(root.querySelector('.svw-step-2')).not.toBeNull();
		unmount();
	});

	it('shows Install buttons and progress in Step 2, and green checkmarks when already installed', async () => {
		const { root, unmount } = await mountWizard({ status: makeStatus() });
		(root.querySelector('.svw-next') as HTMLButtonElement).click();
		await flush();

		expect(root.querySelector('.svw-step-2')).not.toBeNull();
		expect(root.querySelector('.svw-gigaam-install')).not.toBeNull();
		expect(root.querySelector('.svw-denoiser-install')).not.toBeNull();

		sttModels.items = [
			{
				model: 'gigaam',
				label: 'GigaAM v4',
				supported: true,
				installed: true,
				installing: false,
				sizeBytes: 247_400_177,
				progress: 1,
				error: null,
			},
		];
		sttDenoiser.info = {
			...sttDenoiser.info,
			installed: true,
			progress: 1,
		};
		await nextTick();

		expect(root.querySelector('.svw-gigaam-ok')).not.toBeNull();
		expect(root.querySelector('.svw-denoiser-ok')).not.toBeNull();
		expect(root.querySelector('.svw-ready-note')).not.toBeNull();
		unmount();
	});

	it('enables system voice, captures hotkey, and toggles pause media in Step 3', async () => {
		const { root, unmount } = await mountWizard({ status: makeStatus() });
		(root.querySelector('[data-step="3"]') as HTMLButtonElement).click();
		await flush();

		expect(root.querySelector('.svw-step-3')).not.toBeNull();

		const enableBox = root.querySelector(
			'.svw-enable-toggle',
		) as HTMLInputElement;
		enableBox.checked = true;
		enableBox.dispatchEvent(new Event('change'));
		await flush();

		expect(systemVoice.settings.enabled).toBe(true);
		expect(invoke).toHaveBeenCalledWith(
			'system_voice_apply',
			expect.objectContaining({
				settings: expect.objectContaining({ enabled: true }),
			}),
		);

		const hotkeyInput = root.querySelector(
			'.svw-hotkey-input',
		) as HTMLInputElement;
		hotkeyInput.dispatchEvent(
			new KeyboardEvent('keydown', {
				key: 'L',
				code: 'KeyL',
				ctrlKey: true,
				shiftKey: true,
				bubbles: true,
				cancelable: true,
			}),
		);
		await flush();
		expect(systemVoice.settings.hotkey).toBe('Control+Shift+L');

		const pauseBox = root.querySelector('.svw-pause-media') as HTMLInputElement;
		pauseBox.checked = false;
		pauseBox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.pauseMediaDuringDictation).toBe(false);

		const toggleBtn = root.querySelector(
			'.svw-trigger-mode [data-mode="toggle"]',
		) as HTMLButtonElement;
		toggleBtn.click();
		await flush();
		expect(systemVoice.settings.triggerMode).toBe('toggle');
		expect(invoke).toHaveBeenCalledWith(
			'system_voice_apply',
			expect.objectContaining({
				settings: expect.objectContaining({ triggerMode: 'toggle' }),
			}),
		);
		unmount();
	});

	it('updates Step 4 prompt dynamically for toggle mode and persists trigger mode in SystemVoiceCard', async () => {
		systemVoice.update({
			enabled: true,
			hotkey: 'Control+Shift+L',
			triggerMode: 'toggle',
		});
		const { root, unmount } = await mountWizard({
			locale: 'en',
			status: makeStatus(),
		});
		(root.querySelector('[data-step="4"]') as HTMLButtonElement).click();
		await flush();
		expect(root.querySelector('.svw-instruction')?.textContent).toContain(
			'Tap Control+Shift+L to start',
		);
		unmount();

		const card = await mountCard('en');
		const holdBtn = card.root.querySelector(
			'.svc-trigger-mode [data-mode="hold"]',
		) as HTMLButtonElement;
		holdBtn.click();
		await flush();
		expect(systemVoice.settings.triggerMode).toBe('hold');
		card.unmount();
	});

	it('runs Step 4 live sandbox, tracks live state, detects dictated text, and marks completed on Finish', async () => {
		systemVoice.update({ enabled: true, hotkey: 'Control+Shift+L' });
		const onClose = jest.fn();
		const onComplete = jest.fn();
		const { root, completedKey, unmount } = await mountWizard({
			locale: 'ru',
			status: makeStatus(),
			onClose,
			onComplete,
		});

		(root.querySelector('[data-step="4"]') as HTMLButtonElement).click();
		await flush();

		expect(root.querySelector('.svw-step-4')).not.toBeNull();
		expect(root.querySelector('.svw-instruction')?.textContent).toContain(
			'Control+Shift+L',
		);

		const badge = () => root.querySelector('.svw-state-badge') as HTMLElement;
		expect(badge().dataset.state).toBe('idle');

		listeners[SYSTEM_VOICE_STATE_EVENT]?.({
			payload: makeStatus({ state: 'listening' }),
		});
		await nextTick();
		expect(badge().dataset.state).toBe('listening');

		listeners[SYSTEM_VOICE_STATE_EVENT]?.({
			payload: makeStatus({ state: 'transcribing' }),
		});
		await nextTick();
		expect(badge().dataset.state).toBe('transcribing');

		expect(root.querySelector('.svw-success')).toBeNull();

		const sandbox = root.querySelector('.svw-sandbox') as HTMLTextAreaElement;
		sandbox.value = 'Привет, это тест системной диктовки!';
		sandbox.dispatchEvent(new Event('input'));
		await nextTick();

		expect(root.querySelector('.svw-success')).not.toBeNull();
		expect(root.querySelector('.svw-success')?.textContent).toContain(
			'Telegram, Cursor, Jira',
		);

		(root.querySelector('.svw-finish') as HTMLButtonElement).click();
		await flush();

		expect(localStorage.getItem(completedKey)).toBe('1');
		expect(onComplete).toHaveBeenCalledTimes(1);
		expect(onClose).toHaveBeenCalledTimes(1);
		unmount();
	});

	it('renders Setup guide button and dismissible callout banner in SystemVoiceCard', async () => {
		const { root, unmount } = await mountCard('en');

		expect(root.querySelector('.svc-wizard-btn')).not.toBeNull();
		expect(root.querySelector('.svc-wizard-banner')).not.toBeNull();
		expect(root.querySelector('.svc-wizard-banner-cta')?.textContent).toContain(
			'Set up voice dictation in 1 minute',
		);

		(root.querySelector('.svc-wizard-banner-cta') as HTMLButtonElement).click();
		await flush();
		expect(root.querySelector('.svw')).not.toBeNull();
		expect(root.querySelector('.svc-wizard-banner')).toBeNull();

		(root.querySelector('.svw-close') as HTMLButtonElement).click();
		await flush();
		expect(root.querySelector('.svw')).toBeNull();
		expect(root.querySelector('.svc-wizard-banner')).not.toBeNull();

		(
			root.querySelector('.svc-wizard-banner-dismiss') as HTMLButtonElement
		).click();
		await flush();
		expect(root.querySelector('.svc-wizard-banner')).toBeNull();
		unmount();
	});

	it('toggles pinTargetWindow, followKeyboardLayoutLang, liveStreamingPreview and clicks Retry last in SystemVoiceCard', async () => {
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'system_voice_status') {
				return makeStatus({
					state: 'error',
					lastError: 'Temporary STT failure',
					canRetry: true,
				});
			}
			if (cmd === 'system_voice_apply') return makeStatus();
			if (cmd === 'system_voice_retry_last') {
				return makeStatus({
					state: 'idle',
					lastError: null,
					canRetry: false,
				});
			}
			if (cmd === 'system_voice_input_devices') return [];
			return undefined;
		});

		const { root, unmount } = await mountCard('en');

		const retryBtn = root.querySelector('.svc-retry-last') as HTMLButtonElement;
		expect(retryBtn).not.toBeNull();
		expect(retryBtn.textContent?.trim()).toBe('Retry last');
		retryBtn.click();
		await flush();
		expect(invoke).toHaveBeenCalledWith('system_voice_retry_last');

		const pinBox = root.querySelector('.svc-pin-target') as HTMLInputElement;
		expect(pinBox.checked).toBe(true);
		pinBox.checked = false;
		pinBox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.pinTargetWindow).toBe(false);

		const langBox = root.querySelector(
			'.svc-follow-layout-lang',
		) as HTMLInputElement;
		expect(langBox.checked).toBe(false);
		langBox.checked = true;
		langBox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.followKeyboardLayoutLang).toBe(true);

		const previewBox = root.querySelector(
			'.svc-live-preview',
		) as HTMLInputElement;
		expect(previewBox.checked).toBe(false);
		previewBox.checked = true;
		previewBox.dispatchEvent(new Event('change'));
		await flush();
		expect(systemVoice.settings.liveStreamingPreview).toBe(true);

		unmount();
	});
});

describe('VoiceTab.vue system voice accordions & GigaAM summary', () => {
	const desktopMock = require('../../utils/desktop') as {
		isDesktopApp: jest.Mock;
		desktopPlatform: jest.Mock;
	};

	const loadVoiceTab = (): Component => {
		const cache = new Map<string, Component>();
		const load = (name: string): Component => {
			const hit = cache.get(name);
			if (hit) return hit;
			const exports = loadSfc(name, (id) => {
				if (id.endsWith('.vue')) {
					return load(id.replace(/^.*\//, '').replace('.vue', ''));
				}
				if (id === './viewHelpers') return require('../components/viewHelpers');
				if (id === '../stt/localLlm') return require('../stt/localLlm');
				if (id === '../stt/systemVoiceStats')
					return require('../stt/systemVoiceStats');
				if (id === '../stt/talkV4Settings')
					return require('../stt/talkV4Settings');
				if (id === '../stt/voiceStatus') return require('../stt/voiceStatus');
				if (id === '../tts/externalVoice')
					return require('../tts/externalVoice');
				if (id === '../tts/voicePack') return require('../tts/voicePack');
				return undefined;
			});
			const comp = exports.default as Component;
			cache.set(name, comp);
			return comp;
		};
		return load('VoiceTab');
	};

	const mountVoiceTab = async () => {
		const Comp = loadVoiceTab();
		const i18n = createI18n({
			legacy: true,
			locale: 'en',
			messages: { en: { manager: enManager } },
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

	beforeEach(() => {
		desktopMock.isDesktopApp.mockReturnValue(true);
		desktopMock.desktopPlatform.mockReturnValue('macos');
		invoke.mockReset();
		listen.mockReset();
		listen.mockResolvedValue(() => {});
		localLlm.loaded = true;
		localLlm.items = [];
		systemVoice.update(defaultSystemVoiceSettings());
		sttSettings.settings.engine = 'local';
		sttSettings.settings.localModel = 'gigaam';
		sttModels.items = [
			{
				model: 'gigaam',
				label: 'GigaAM v4 (Russian + IT, offline)',
				supported: true,
				installed: true,
				installing: false,
				sizeBytes: 247_400_177,
				progress: 1,
				error: null,
			},
		];
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'system_voice_status') return makeStatus();
			if (cmd === 'system_voice_input_devices') return [];
			if (cmd === 'system_voice_stats') {
				return {
					period: 'all',
					totalWords: 420,
					totalSessions: 12,
					totalDurationMs: 60_000,
					avgWpm: 140,
					timeSavedMs: 180_000,
					streakDays: 3,
					topApps: [],
					byModel: [],
					recent: [],
				};
			}
			if (cmd === 'manager_stt_models') return sttModels.items;
			if (cmd === 'manager_stt_denoiser_status') {
				return {
					model: 'dpdfnet-baseline',
					label: 'DPDFNet',
					supported: true,
					installed: true,
					installing: false,
					sizeBytes: 2_936_012,
				};
			}
			if (cmd === 'local_llm_list_models') return [];
			if (cmd === 'local_llm_status') {
				return {
					supported: true,
					state: 'stopped',
					activeModelLabel: null,
					serverInstalled: false,
				};
			}
			if (cmd === 'tts_settings_get') {
				return {
					mode: 'off',
					http: { baseUrl: '', model: '', voice: '', allowRemote: false },
					command: { argv: [], timeoutSecs: 20 },
				};
			}
			if (cmd === 'tts_external_health') {
				return {
					configured: false,
					mode: 'off',
					healthy: true,
					lastError: null,
				};
			}
			return undefined;
		});
	});

	it('wraps the 3 System Voice panels in collapsed VoiceSection accordions with live summaries and drops Whisper prefix for GigaAM', async () => {
		systemVoice.update({
			enabled: true,
			hotkey: 'Control+Shift+L',
			dictionaryTerms: ['TMGR', 'Hetzner'],
			autoModesEnabled: true,
		});
		const { root, unmount } = await mountVoiceTab();

		expect(root.querySelector('#vs-stt .vs-status')?.textContent?.trim()).toBe(
			'Ready · GigaAM v4 (Russian + IT, offline)',
		);

		const sysVoice = root.querySelector('#vs-sysVoice') as HTMLElement;
		const sysPower = root.querySelector('#vs-sysPower') as HTMLElement;
		const sysStats = root.querySelector('#vs-sysStats') as HTMLElement;
		expect(sysVoice).not.toBeNull();
		expect(sysPower).not.toBeNull();
		expect(sysStats).not.toBeNull();

		expect(sysVoice.classList.contains('open')).toBe(false);
		expect(sysPower.classList.contains('open')).toBe(false);
		expect(sysStats.classList.contains('open')).toBe(false);

		expect(sysVoice.querySelector('.vs-dot.vs-done')).not.toBeNull();
		expect(sysVoice.querySelector('.vs-status')?.textContent?.trim()).toBe(
			'Ready · Control+Shift+L',
		);
		expect(sysPower.querySelector('.vs-status')?.textContent?.trim()).toBe(
			'2 terms · Auto modes',
		);
		expect(sysStats.querySelector('.vs-status')?.textContent?.trim()).toBe(
			'420 words · 3m saved',
		);

		(sysVoice.querySelector('.vs-head') as HTMLButtonElement).click();
		await nextTick();
		expect(sysVoice.classList.contains('open')).toBe(true);
		unmount();
	});

	it('hides the System Voice sections outside macOS desktop', async () => {
		desktopMock.desktopPlatform.mockReturnValue('windows');
		const { root, unmount } = await mountVoiceTab();
		expect(root.querySelector('#vs-sysVoice')).toBeNull();
		expect(root.querySelector('#vs-sysPower')).toBeNull();
		expect(root.querySelector('#vs-sysStats')).toBeNull();
		unmount();
	});
});
