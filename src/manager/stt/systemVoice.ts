import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { reactive } from 'vue';
import { desktopPlatform, isDesktopApp } from '../../utils/desktop';
import { parseCustomPhrases } from './commandRouter';
import { sttSettings } from './talkMode';
import { talkV4 } from './talkV4Settings';
import { parseDictionary, type DictionaryEntry } from './textPipeline';

export interface ReplacementRule {
	from: string;
	to: string;
}

export interface VoiceSnippet {
	trigger: string;
	content: string;
}

export type WritingMode = 'default' | 'chat' | 'code' | 'formal';

export type TriggerMode = 'hold' | 'toggle';

export interface AppModeOverride {
	app: string;
	mode: WritingMode;
}

export interface SystemVoiceSettings {
	enabled: boolean;
	hotkey: string;
	triggerMode: TriggerMode;
	sendCommandEnabled: boolean;
	switchCommandEnabled: boolean;
	aliases: string;
	blockedApps: string[];
	cues: boolean;
	pauseMediaDuringDictation: boolean;
	pinTargetWindow: boolean;
	followKeyboardLayoutLang: boolean;
	liveStreamingPreview: boolean;
	inputDeviceName: string;
	dictionaryTerms: string[];
	replacements: ReplacementRule[];
	autoModesEnabled: boolean;
	appModeOverrides: AppModeOverride[];
	selectedTextRewriteEnabled: boolean;
	snippets: VoiceSnippet[];
	fillerCleanupEnabled: boolean;
	selfCorrectionEnabled: boolean;
	translateTargetLang: string;
	customModePrompts: Partial<Record<WritingMode, string>>;
	actionEnabled: boolean;
	actionHotkey: string;
	actionDefaultPage: string;
}

export interface SystemVoiceSnapshot extends SystemVoiceSettings {
	dictionary: DictionaryEntry[];
	sendPhrases: string[];
}

export type SystemVoiceState =
	'idle' | 'listening' | 'transcribing' | 'executing' | 'paused' | 'error';

export type SystemVoicePermission = 'microphone' | 'accessibility';

export interface SystemVoiceStatus {
	supported: boolean;
	state: SystemVoiceState;
	mic: 'granted' | 'denied' | 'undetermined';
	accessibility: boolean;
	hotkeyOk: boolean;
	hotkeyError: string | null;
	actionHotkeyOk?: boolean;
	actionHotkeyError?: string | null;
	lastError: string | null;
	lastCommand: string | null;
	engineReady: boolean;
	canRetry?: boolean;
}

export const SYSTEM_VOICE_STATE_EVENT = 'manager://system-voice-state';
export const SYSTEM_VOICE_ACTION_REQUEST_EVENT =
	'system-voice://action-request';
export const SYSTEM_VOICE_WIZARD_COMPLETED_KEY =
	'tmgr.systemVoice.wizardCompleted.v1';

export interface SystemVoiceActionRequest {
	id: string;
	transcript: string;
	defaultPage: string;
}

const STORAGE_KEY = 'tmgr.systemVoice.v1';
const DEFAULT_HOTKEY = 'Control+Shift+Space';
export const DEFAULT_ACTION_HOTKEY = 'Control+Shift+A';
export const DEFAULT_ACTION_PAGE = 'Quick Notes';
const HOTKEY_PATTERN = /^[A-Za-z0-9]+(\+[A-Za-z0-9]+)*$/;
const MAX_HOTKEY_LENGTH = 64;
const MAX_ALIASES_LENGTH = 4_000;
const MAX_BLOCKED_APPS = 50;
const MAX_DEVICE_NAME_LENGTH = 256;
const MAX_DICTIONARY_TERMS = 500;
const MAX_REPLACEMENTS = 500;
const MAX_MODE_OVERRIDES = 200;
const MAX_SNIPPETS = 200;
const MAX_SNIPPET_CONTENT_LENGTH = 4_000;
const MAX_CUSTOM_PROMPT_LENGTH = 1_000;
const MAX_LANG_CODE_LENGTH = 16;
const MAX_FIELD_LENGTH = 200;
const WRITING_MODES: ReadonlySet<WritingMode> = new Set([
	'default',
	'chat',
	'code',
	'formal',
]);
const TRIGGER_MODES: ReadonlySet<TriggerMode> = new Set(['hold', 'toggle']);

export const TRANSLATE_TARGET_LANGS = ['en', 'ru', 'pl', 'de', 'es'] as const;

export const defaultSystemVoiceSettings = (): SystemVoiceSettings => ({
	enabled: false,
	hotkey: DEFAULT_HOTKEY,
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
	actionHotkey: DEFAULT_ACTION_HOTKEY,
	actionDefaultPage: DEFAULT_ACTION_PAGE,
});

const isBoolean = (value: unknown): value is boolean =>
	typeof value === 'boolean';

const isWritingMode = (value: unknown): value is WritingMode =>
	typeof value === 'string' && WRITING_MODES.has(value as WritingMode);

const isTriggerMode = (value: unknown): value is TriggerMode =>
	typeof value === 'string' && TRIGGER_MODES.has(value as TriggerMode);

const sanitizeHotkey = (value: unknown, fallback: string): string => {
	if (typeof value !== 'string') return fallback;
	const hotkey = value.trim();
	return hotkey.length <= MAX_HOTKEY_LENGTH && HOTKEY_PATTERN.test(hotkey)
		? hotkey
		: fallback;
};

const sanitizeBlockedApps = (value: unknown, fallback: string[]): string[] => {
	if (!Array.isArray(value)) return fallback;
	return value
		.filter((item): item is string => typeof item === 'string')
		.map((item) => item.trim())
		.filter((item) => item !== '')
		.slice(0, MAX_BLOCKED_APPS);
};

const sanitizeDictionaryTerms = (
	value: unknown,
	fallback: string[],
): string[] => {
	if (!Array.isArray(value)) return fallback;
	const seen = new Set<string>();
	const out: string[] = [];
	for (const item of value) {
		if (typeof item !== 'string') continue;
		const term = item.trim().slice(0, MAX_FIELD_LENGTH);
		if (!term) continue;
		const key = term.toLowerCase();
		if (seen.has(key)) continue;
		seen.add(key);
		out.push(term);
		if (out.length >= MAX_DICTIONARY_TERMS) break;
	}
	return out;
};

const sanitizeReplacements = (
	value: unknown,
	fallback: ReplacementRule[],
): ReplacementRule[] => {
	if (!Array.isArray(value)) return fallback;
	const out: ReplacementRule[] = [];
	for (const item of value) {
		if (!item || typeof item !== 'object') continue;
		const rec = item as Partial<Record<keyof ReplacementRule, unknown>>;
		if (typeof rec.from !== 'string' || typeof rec.to !== 'string') continue;
		const from = rec.from.trim().slice(0, MAX_FIELD_LENGTH);
		if (!from) continue;
		const to = rec.to.slice(0, MAX_FIELD_LENGTH);
		out.push({ from, to });
		if (out.length >= MAX_REPLACEMENTS) break;
	}
	return out;
};

const sanitizeAppModeOverrides = (
	value: unknown,
	fallback: AppModeOverride[],
): AppModeOverride[] => {
	if (!Array.isArray(value)) return fallback;
	const out: AppModeOverride[] = [];
	for (const item of value) {
		if (!item || typeof item !== 'object') continue;
		const rec = item as Partial<Record<keyof AppModeOverride, unknown>>;
		if (typeof rec.app !== 'string' || !isWritingMode(rec.mode)) continue;
		const app = rec.app.trim().slice(0, MAX_FIELD_LENGTH);
		if (!app) continue;
		out.push({ app, mode: rec.mode });
		if (out.length >= MAX_MODE_OVERRIDES) break;
	}
	return out;
};

const sanitizeSnippets = (
	value: unknown,
	fallback: VoiceSnippet[],
): VoiceSnippet[] => {
	if (!Array.isArray(value)) return fallback;
	const out: VoiceSnippet[] = [];
	for (const item of value) {
		if (!item || typeof item !== 'object') continue;
		const rec = item as Partial<Record<keyof VoiceSnippet, unknown>>;
		if (typeof rec.trigger !== 'string' || typeof rec.content !== 'string')
			continue;
		const trigger = rec.trigger.trim().slice(0, MAX_FIELD_LENGTH);
		if (!trigger) continue;
		const content = rec.content.slice(0, MAX_SNIPPET_CONTENT_LENGTH);
		out.push({ trigger, content });
		if (out.length >= MAX_SNIPPETS) break;
	}
	return out;
};

const sanitizeCustomModePrompts = (
	value: unknown,
	fallback: Partial<Record<WritingMode, string>>,
): Partial<Record<WritingMode, string>> => {
	if (!value || typeof value !== 'object' || Array.isArray(value))
		return fallback;
	const out: Partial<Record<WritingMode, string>> = {};
	for (const [key, val] of Object.entries(value as Record<string, unknown>)) {
		if (!isWritingMode(key) || typeof val !== 'string') continue;
		const trimmed = val.trim().slice(0, MAX_CUSTOM_PROMPT_LENGTH);
		if (!trimmed) continue;
		out[key] = trimmed;
	}
	return out;
};

export const sanitizeSystemVoiceSettings = (
	raw: unknown,
): SystemVoiceSettings => {
	const base = defaultSystemVoiceSettings();
	if (!raw || typeof raw !== 'object') return base;
	const src = raw as Partial<Record<keyof SystemVoiceSettings, unknown>>;
	return {
		enabled: isBoolean(src.enabled) ? src.enabled : base.enabled,
		hotkey: sanitizeHotkey(src.hotkey, base.hotkey),
		triggerMode: isTriggerMode(src.triggerMode)
			? src.triggerMode
			: base.triggerMode,
		sendCommandEnabled: isBoolean(src.sendCommandEnabled)
			? src.sendCommandEnabled
			: base.sendCommandEnabled,
		switchCommandEnabled: isBoolean(src.switchCommandEnabled)
			? src.switchCommandEnabled
			: base.switchCommandEnabled,
		aliases:
			typeof src.aliases === 'string'
				? src.aliases.slice(0, MAX_ALIASES_LENGTH)
				: base.aliases,
		blockedApps: sanitizeBlockedApps(src.blockedApps, base.blockedApps),
		cues: isBoolean(src.cues) ? src.cues : base.cues,
		pauseMediaDuringDictation: isBoolean(src.pauseMediaDuringDictation)
			? src.pauseMediaDuringDictation
			: base.pauseMediaDuringDictation,
		pinTargetWindow: isBoolean(src.pinTargetWindow)
			? src.pinTargetWindow
			: base.pinTargetWindow,
		followKeyboardLayoutLang: isBoolean(src.followKeyboardLayoutLang)
			? src.followKeyboardLayoutLang
			: base.followKeyboardLayoutLang,
		liveStreamingPreview: isBoolean(src.liveStreamingPreview)
			? src.liveStreamingPreview
			: base.liveStreamingPreview,
		inputDeviceName:
			typeof src.inputDeviceName === 'string'
				? src.inputDeviceName.slice(0, MAX_DEVICE_NAME_LENGTH)
				: base.inputDeviceName,
		dictionaryTerms: sanitizeDictionaryTerms(
			src.dictionaryTerms,
			base.dictionaryTerms,
		),
		replacements: sanitizeReplacements(src.replacements, base.replacements),
		autoModesEnabled: isBoolean(src.autoModesEnabled)
			? src.autoModesEnabled
			: base.autoModesEnabled,
		appModeOverrides: sanitizeAppModeOverrides(
			src.appModeOverrides,
			base.appModeOverrides,
		),
		selectedTextRewriteEnabled: isBoolean(src.selectedTextRewriteEnabled)
			? src.selectedTextRewriteEnabled
			: base.selectedTextRewriteEnabled,
		snippets: sanitizeSnippets(src.snippets, base.snippets),
		fillerCleanupEnabled: isBoolean(src.fillerCleanupEnabled)
			? src.fillerCleanupEnabled
			: base.fillerCleanupEnabled,
		selfCorrectionEnabled: isBoolean(src.selfCorrectionEnabled)
			? src.selfCorrectionEnabled
			: base.selfCorrectionEnabled,
		translateTargetLang:
			typeof src.translateTargetLang === 'string'
				? src.translateTargetLang.trim().slice(0, MAX_LANG_CODE_LENGTH)
				: base.translateTargetLang,
		customModePrompts: sanitizeCustomModePrompts(
			src.customModePrompts,
			base.customModePrompts,
		),
		actionEnabled: isBoolean(src.actionEnabled)
			? src.actionEnabled
			: base.actionEnabled,
		actionHotkey: sanitizeHotkey(src.actionHotkey, base.actionHotkey),
		actionDefaultPage:
			typeof src.actionDefaultPage === 'string' &&
			src.actionDefaultPage.trim() !== ''
				? src.actionDefaultPage.trim().slice(0, MAX_FIELD_LENGTH)
				: base.actionDefaultPage,
	};
};

const readStored = (): SystemVoiceSettings => {
	try {
		const raw = globalThis.localStorage?.getItem(STORAGE_KEY);
		return sanitizeSystemVoiceSettings(raw ? JSON.parse(raw) : null);
	} catch {
		return defaultSystemVoiceSettings();
	}
};

export const systemVoice = reactive({
	settings: readStored(),
	update(patch: Partial<SystemVoiceSettings>): void {
		systemVoice.settings = sanitizeSystemVoiceSettings({
			...systemVoice.settings,
			...patch,
		});
		try {
			globalThis.localStorage?.setItem(
				STORAGE_KEY,
				JSON.stringify(systemVoice.settings),
			);
		} catch {
			// storage unavailable: the settings stay in memory for this session
		}
	},
});

export const canEnableSystemVoice = (
	status: Pick<SystemVoiceStatus, 'mic' | 'accessibility'> | null | undefined,
): boolean => status?.mic === 'granted' && status.accessibility === true;

export const buildSystemVoiceSnapshot = (): SystemVoiceSnapshot => ({
	...systemVoice.settings,
	blockedApps: [...systemVoice.settings.blockedApps],
	dictionaryTerms: [...systemVoice.settings.dictionaryTerms],
	replacements: systemVoice.settings.replacements.map((r) => ({ ...r })),
	appModeOverrides: systemVoice.settings.appModeOverrides.map((o) => ({
		...o,
	})),
	snippets: systemVoice.settings.snippets.map((s) => ({ ...s })),
	customModePrompts: { ...systemVoice.settings.customModePrompts },
	dictionary: parseDictionary(talkV4.settings.dictionary),
	sendPhrases: parseCustomPhrases(sttSettings.settings.sendPhrases),
});

export const pushSystemVoiceSettings = (): Promise<SystemVoiceStatus> =>
	invoke<SystemVoiceStatus>('system_voice_apply', {
		settings: buildSystemVoiceSnapshot(),
	});

export const fetchSystemVoiceStatus = (): Promise<SystemVoiceStatus> =>
	invoke<SystemVoiceStatus>('system_voice_status');

export const requestSystemVoicePermission = (
	kind: SystemVoicePermission,
): Promise<void> => invoke<void>('system_voice_request_permission', { kind });

export const listSystemVoiceInputDevices = (): Promise<string[]> =>
	invoke<string[]>('system_voice_input_devices');

export const retryLastSystemVoice = (): Promise<SystemVoiceStatus> =>
	invoke<SystemVoiceStatus>('system_voice_retry_last');

export const setSystemVoiceInAppActive = async (
	active: boolean,
): Promise<void> => {
	if (!isDesktopApp() || desktopPlatform() !== 'macos') return;
	try {
		await invoke<void>('system_voice_set_in_app_voice_active', { active });
	} catch {
		return;
	}
};

export const subscribeSystemVoiceState = (
	handler: (status: SystemVoiceStatus) => void,
): Promise<UnlistenFn> =>
	listen<SystemVoiceStatus>(SYSTEM_VOICE_STATE_EVENT, (event) =>
		handler(event.payload),
	);

export const subscribeSystemVoiceActionRequests = (
	handler: (request: SystemVoiceActionRequest) => void,
): Promise<UnlistenFn> =>
	listen<SystemVoiceActionRequest>(SYSTEM_VOICE_ACTION_REQUEST_EVENT, (event) =>
		handler(event.payload),
	);

export const reportSystemVoiceActionResult = (
	id: string,
	ok: boolean,
	message: string,
): Promise<void> =>
	invoke<void>('system_voice_action_result', { id, ok, message });

export const bootSystemVoice = async (): Promise<void> => {
	if (!isDesktopApp() || desktopPlatform() !== 'macos') return;
	try {
		if (!sttSettings.loaded) await sttSettings.load();
		const status = await fetchSystemVoiceStatus();
		if (!status.supported) return;
		await pushSystemVoiceSettings();
	} catch {
		return;
	}
};
