import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { reactive } from 'vue';
import { desktopPlatform, isDesktopApp } from '../../utils/desktop';
import { parseCustomPhrases } from './commandRouter';
import { sttSettings } from './talkMode';
import { talkV4 } from './talkV4Settings';
import { parseDictionary, type DictionaryEntry } from './textPipeline';

export interface SystemVoiceSettings {
	enabled: boolean;
	hotkey: string;
	sendCommandEnabled: boolean;
	switchCommandEnabled: boolean;
	aliases: string;
	blockedApps: string[];
	cues: boolean;
	pauseMediaDuringDictation: boolean;
	inputDeviceName: string;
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
	lastError: string | null;
	lastCommand: string | null;
	engineReady: boolean;
}

export const SYSTEM_VOICE_STATE_EVENT = 'manager://system-voice-state';

const STORAGE_KEY = 'tmgr.systemVoice.v1';
const DEFAULT_HOTKEY = 'Control+Shift+Space';
const HOTKEY_PATTERN = /^[A-Za-z0-9]+(\+[A-Za-z0-9]+)*$/;
const MAX_HOTKEY_LENGTH = 64;
const MAX_ALIASES_LENGTH = 4_000;
const MAX_BLOCKED_APPS = 50;
const MAX_DEVICE_NAME_LENGTH = 256;

export const defaultSystemVoiceSettings = (): SystemVoiceSettings => ({
	enabled: false,
	hotkey: DEFAULT_HOTKEY,
	sendCommandEnabled: false,
	switchCommandEnabled: true,
	aliases: '',
	blockedApps: [],
	cues: true,
	pauseMediaDuringDictation: true,
	inputDeviceName: '',
});

const isBoolean = (value: unknown): value is boolean =>
	typeof value === 'boolean';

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

export const sanitizeSystemVoiceSettings = (
	raw: unknown,
): SystemVoiceSettings => {
	const base = defaultSystemVoiceSettings();
	if (!raw || typeof raw !== 'object') return base;
	const src = raw as Partial<Record<keyof SystemVoiceSettings, unknown>>;
	return {
		enabled: isBoolean(src.enabled) ? src.enabled : base.enabled,
		hotkey: sanitizeHotkey(src.hotkey, base.hotkey),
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
		inputDeviceName:
			typeof src.inputDeviceName === 'string'
				? src.inputDeviceName.slice(0, MAX_DEVICE_NAME_LENGTH)
				: base.inputDeviceName,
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

export const subscribeSystemVoiceState = (
	handler: (status: SystemVoiceStatus) => void,
): Promise<UnlistenFn> =>
	listen<SystemVoiceStatus>(SYSTEM_VOICE_STATE_EVENT, (event) =>
		handler(event.payload),
	);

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
