import { invoke } from '@tauri-apps/api/core';
import * as desktop from '../../../utils/desktop';
import { parseCustomPhrases } from '../commandRouter';
import {
	bootSystemVoice,
	buildSystemVoiceSnapshot,
	canEnableSystemVoice,
	defaultSystemVoiceSettings,
	pushSystemVoiceSettings,
	reportSystemVoiceActionResult,
	retryLastSystemVoice,
	sanitizeSystemVoiceSettings,
	setSystemVoiceInAppActive,
	systemVoice,
} from '../systemVoice';
import { sttSettings } from '../talkMode';
import { talkV4 } from '../talkV4Settings';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const mockedInvoke = invoke as jest.MockedFunction<typeof invoke>;

describe('system voice settings defaults', () => {
	it('starts disabled with the documented defaults', () => {
		expect(defaultSystemVoiceSettings()).toEqual({
			enabled: false,
			hotkey: 'Control+Shift+Space',
			triggerMode: 'hold',
			sendCommandEnabled: false,
			switchCommandEnabled: true,
			aliases: '',
			blockedApps: [],
			cues: true,
			pauseMediaDuringDictation: true,
			pinTargetWindow: true,
			followKeyboardLayoutLang: false,
			liveStreamingPreview: false,
			inputDeviceName: '',
			dictionaryTerms: [],
			replacements: [],
			autoModesEnabled: true,
			appModeOverrides: [],
			selectedTextRewriteEnabled: true,
			snippets: [],
			fillerCleanupEnabled: true,
			selfCorrectionEnabled: true,
			translateTargetLang: '',
			customModePrompts: {},
			actionEnabled: false,
			actionHotkey: 'Control+Shift+A',
			actionDefaultPage: 'Quick Notes',
		});
	});

	it('returns defaults for non-object input', () => {
		expect(sanitizeSystemVoiceSettings(null)).toEqual(
			defaultSystemVoiceSettings(),
		);
		expect(sanitizeSystemVoiceSettings('x')).toEqual(
			defaultSystemVoiceSettings(),
		);
	});
});

describe('sanitizeSystemVoiceSettings', () => {
	it('keeps valid values', () => {
		const out = sanitizeSystemVoiceSettings({
			enabled: true,
			hotkey: 'Command+Alt+K',
			triggerMode: 'toggle',
			sendCommandEnabled: true,
			switchCommandEnabled: false,
			aliases: 'Telegram = телеграм',
			blockedApps: ['com.apple.Terminal'],
			cues: false,
			pauseMediaDuringDictation: false,
			pinTargetWindow: false,
			followKeyboardLayoutLang: true,
			liveStreamingPreview: true,
			inputDeviceName: 'MacBook Pro Microphone',
			dictionaryTerms: ['TMGR', 'Hetzner', 'tmgr'],
			replacements: [{ from: 'манул', to: 'Manul' }],
			autoModesEnabled: false,
			appModeOverrides: [{ app: 'ru.keepcoder.Telegram', mode: 'formal' }],
			selectedTextRewriteEnabled: false,
			snippets: [
				{
					trigger: 'my calendar',
					content: 'https://cal.example.com/u/me\nMon-Fri',
				},
			],
			fillerCleanupEnabled: false,
			selfCorrectionEnabled: false,
			translateTargetLang: 'en',
			customModePrompts: { chat: 'Keep it brief.' },
			actionEnabled: false,
			actionHotkey: 'Control+Shift+A',
			actionDefaultPage: 'Quick Notes',
		});
		expect(out).toEqual({
			enabled: true,
			hotkey: 'Command+Alt+K',
			triggerMode: 'toggle',
			sendCommandEnabled: true,
			switchCommandEnabled: false,
			aliases: 'Telegram = телеграм',
			blockedApps: ['com.apple.Terminal'],
			cues: false,
			pauseMediaDuringDictation: false,
			pinTargetWindow: false,
			followKeyboardLayoutLang: true,
			liveStreamingPreview: true,
			inputDeviceName: 'MacBook Pro Microphone',
			dictionaryTerms: ['TMGR', 'Hetzner'],
			replacements: [{ from: 'манул', to: 'Manul' }],
			autoModesEnabled: false,
			appModeOverrides: [{ app: 'ru.keepcoder.Telegram', mode: 'formal' }],
			selectedTextRewriteEnabled: false,
			snippets: [
				{
					trigger: 'my calendar',
					content: 'https://cal.example.com/u/me\nMon-Fri',
				},
			],
			fillerCleanupEnabled: false,
			selfCorrectionEnabled: false,
			translateTargetLang: 'en',
			customModePrompts: { chat: 'Keep it brief.' },
			actionEnabled: false,
			actionHotkey: 'Control+Shift+A',
			actionDefaultPage: 'Quick Notes',
		});
	});

	it('falls back per field on wrong types', () => {
		const out = sanitizeSystemVoiceSettings({
			enabled: 'yes',
			triggerMode: 'invalid',
			sendCommandEnabled: 1,
			switchCommandEnabled: null,
			cues: 'no',
			pauseMediaDuringDictation: 'nope',
			pinTargetWindow: 'nope',
			followKeyboardLayoutLang: 1,
			liveStreamingPreview: 'yes',
			aliases: 42,
			inputDeviceName: {},
		});
		expect(out).toEqual(defaultSystemVoiceSettings());
	});

	it.each(['', 'Control+', '+Space', 'Control+Shift Space', 'Control;Space'])(
		'replaces malformed hotkey %j with the default',
		(hotkey) => {
			expect(sanitizeSystemVoiceSettings({ hotkey }).hotkey).toBe(
				'Control+Shift+Space',
			);
		},
	);

	it('rejects a non-string hotkey and an overlong one', () => {
		expect(sanitizeSystemVoiceSettings({ hotkey: 7 }).hotkey).toBe(
			'Control+Shift+Space',
		);
		expect(
			sanitizeSystemVoiceSettings({ hotkey: `Control+${'A'.repeat(70)}` })
				.hotkey,
		).toBe('Control+Shift+Space');
	});

	it('caps aliases at 4000 characters', () => {
		const out = sanitizeSystemVoiceSettings({ aliases: 'a'.repeat(5000) });
		expect(out.aliases).toHaveLength(4000);
	});

	it('trims blocked apps, drops empty entries and caps the list at 50', () => {
		const input = [
			'  com.apple.Terminal  ',
			'',
			'   ',
			42,
			...Array.from({ length: 60 }, (_, i) => `app.${i}`),
		];
		const out = sanitizeSystemVoiceSettings({ blockedApps: input });
		expect(out.blockedApps).toHaveLength(50);
		expect(out.blockedApps[0]).toBe('com.apple.Terminal');
		expect(out.blockedApps).not.toContain('');
	});

	it('treats a non-array blockedApps as the default list', () => {
		expect(
			sanitizeSystemVoiceSettings({ blockedApps: 'com.x' }).blockedApps,
		).toEqual([]);
	});

	it('sanitizes snippets, translation language, and custom mode prompts', () => {
		const out = sanitizeSystemVoiceSettings({
			snippets: [
				{ trigger: '  ', content: 'ignored' },
				{ trigger: 'cal', content: 'x'.repeat(4500) },
			],
			translateTargetLang: '  de  ',
			customModePrompts: {
				chat: '  Short replies  ',
				code: '   ',
				unknown: 'dropped',
				formal: 'p'.repeat(1200),
			},
		});
		expect(out.snippets).toHaveLength(1);
		expect(out.snippets[0].trigger).toBe('cal');
		expect(out.snippets[0].content).toHaveLength(4000);
		expect(out.translateTargetLang).toBe('de');
		expect(out.customModePrompts).toEqual({
			chat: 'Short replies',
			formal: 'p'.repeat(1000),
		});
	});
});

describe('canEnableSystemVoice', () => {
	const base = { mic: 'granted', accessibility: true } as const;

	it('allows enabling only when microphone and accessibility are both granted', () => {
		expect(canEnableSystemVoice(base)).toBe(true);
		expect(canEnableSystemVoice({ ...base, mic: 'denied' })).toBe(false);
		expect(canEnableSystemVoice({ ...base, mic: 'undetermined' })).toBe(false);
		expect(canEnableSystemVoice({ ...base, accessibility: false })).toBe(false);
	});

	it('blocks enabling while the status is unknown', () => {
		expect(canEnableSystemVoice(null)).toBe(false);
		expect(canEnableSystemVoice(undefined)).toBe(false);
	});
});

describe('buildSystemVoiceSnapshot', () => {
	beforeEach(() => {
		systemVoice.update(defaultSystemVoiceSettings());
		talkV4.update({ dictionary: '' });
		sttSettings.settings.sendPhrases = '';
	});

	it('carries the stored settings plus dictionary and send phrases', () => {
		systemVoice.update({ enabled: true, aliases: 'Telegram = телеграм' });
		talkV4.update({ dictionary: 'kubernetes => Kubernetes' });
		sttSettings.settings.sendPhrases = 'send it, go';

		const snapshot = buildSystemVoiceSnapshot();

		expect(snapshot).toEqual({
			...defaultSystemVoiceSettings(),
			enabled: true,
			aliases: 'Telegram = телеграм',
			dictionary: [{ said: 'kubernetes', insert: 'Kubernetes' }],
			sendPhrases: parseCustomPhrases('send it, go'),
		});
		expect(snapshot.sendPhrases).toEqual(
			expect.arrayContaining(['send it', 'go']),
		);
	});

	it('gives an empty dictionary and no send phrases when none are set', () => {
		const snapshot = buildSystemVoiceSnapshot();
		expect(snapshot.dictionary).toEqual([]);
		expect(snapshot.sendPhrases).toEqual([]);
	});
});

describe('pushSystemVoiceSettings and bootSystemVoice', () => {
	beforeEach(() => {
		mockedInvoke.mockReset();
	});

	it('sends the snapshot to the system_voice_apply command', async () => {
		mockedInvoke.mockResolvedValue({ supported: true });
		await pushSystemVoiceSettings();
		expect(mockedInvoke).toHaveBeenCalledWith('system_voice_apply', {
			settings: buildSystemVoiceSnapshot(),
		});
	});

	it('invokes system_voice_retry_last via retryLastSystemVoice', async () => {
		mockedInvoke.mockResolvedValue({ supported: true, state: 'idle' });
		await retryLastSystemVoice();
		expect(mockedInvoke).toHaveBeenCalledWith('system_voice_retry_last');
	});

	it('does nothing outside the desktop app', async () => {
		await expect(bootSystemVoice()).resolves.toBeUndefined();
		expect(mockedInvoke).not.toHaveBeenCalled();
	});

	it('setSystemVoiceInAppActive is a no-op outside macOS desktop and invokes on macOS desktop', async () => {
		await expect(setSystemVoiceInAppActive(true)).resolves.toBeUndefined();
		expect(mockedInvoke).not.toHaveBeenCalled();

		const deskSpy = jest.spyOn(desktop, 'isDesktopApp').mockReturnValue(true);
		const platSpy = jest
			.spyOn(desktop, 'desktopPlatform')
			.mockReturnValue('macos');
		try {
			mockedInvoke.mockResolvedValue(undefined);
			await setSystemVoiceInAppActive(true);
			expect(mockedInvoke).toHaveBeenCalledWith(
				'system_voice_set_in_app_voice_active',
				{ active: true },
			);
			await setSystemVoiceInAppActive(false);
			expect(mockedInvoke).toHaveBeenCalledWith(
				'system_voice_set_in_app_voice_active',
				{ active: false },
			);
		} finally {
			deskSpy.mockRestore();
			platSpy.mockRestore();
		}
	});

	it('reports voice action outcomes to system_voice_action_result', async () => {
		mockedInvoke.mockResolvedValue(undefined);
		await reportSystemVoiceActionResult(
			'action-1-100',
			true,
			'Task created: Buy milk',
		);
		expect(mockedInvoke).toHaveBeenCalledWith('system_voice_action_result', {
			id: 'action-1-100',
			ok: true,
			message: 'Task created: Buy milk',
		});
	});

	it('sanitizes action hotkey and default notes page', () => {
		const clean = sanitizeSystemVoiceSettings({
			actionEnabled: true,
			actionHotkey: 'Command+Shift+A',
			actionDefaultPage: '  Inbox Notes  ',
		});
		expect(clean.actionEnabled).toBe(true);
		expect(clean.actionHotkey).toBe('Command+Shift+A');
		expect(clean.actionDefaultPage).toBe('Inbox Notes');

		const fallback = sanitizeSystemVoiceSettings({
			actionHotkey: 'bad hotkey!!',
			actionDefaultPage: '   ',
		});
		expect(fallback.actionHotkey).toBe('Control+Shift+A');
		expect(fallback.actionDefaultPage).toBe('Quick Notes');
	});
});
