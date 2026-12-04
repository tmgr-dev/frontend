import {
	SttAudioCapture,
	type AudioCaptureCallbacks,
	type CaptureSegment,
} from '@/manager/stt/audioCapture';
import type { SttSettings, SttSettingsView } from '@/manager/stt/talkMode';
import { talkV4 } from '@/manager/stt/talkV4Settings';
import { normalizeTechTerms } from '@/manager/stt/techNormalize';
import {
	parseDictionary,
	postProcessDictation,
} from '@/manager/stt/textPipeline';
import {
	llmConfigured,
	polishDictatedTextDetailed,
	type VoiceLlmSettings,
} from '@/manager/stt/voiceLlm';
import { invoke } from '@tauri-apps/api/core';

export type DictationState = 'idle' | 'recording' | 'transcribing';

const CONTROL_CHARS = /[\u0000-\u001f\u007f-\u009f]+/g;
const LINE_BREAKS = /[\r\n\u2028\u2029]+/g;

export const sanitizeDictation = (text: string): string =>
	text
		.replace(LINE_BREAKS, ' ')
		.replace(CONTROL_CHARS, '')
		.replace(/ {2,}/g, ' ')
		.trim();

export const pasteDictation = (
	term: { paste(data: string): void },
	text: string,
): boolean => {
	const clean = sanitizeDictation(text);
	if (!clean) return false;
	term.paste(clean);
	return true;
};

const POLISH_KEY = 'tmgr.terminal.voicePolish';

export const loadPolishFlag = (): boolean => {
	try {
		return globalThis.localStorage?.getItem(POLISH_KEY) === '1';
	} catch {
		return false;
	}
};

export const savePolishFlag = (on: boolean): void => {
	try {
		globalThis.localStorage?.setItem(POLISH_KEY, on ? '1' : '0');
	} catch {
		// the toggle still works for this session
	}
};

type VoiceSettings = Pick<
	SttSettings,
	'pttHotkey' | 'language' | 'techNormalize' | 'inputDeviceId'
> & { llm: VoiceLlmSettings };

interface CaptureLike {
	start(pttMode: boolean, deviceId?: string): Promise<void>;
	flushPtt(): void;
	stop(): void;
}

export interface DictationDeps {
	loadSettings(): Promise<VoiceSettings>;
	createCapture(callbacks: AudioCaptureCallbacks): CaptureLike;
	transcribe(segment: CaptureSegment, settings: VoiceSettings): Promise<string>;
	polish(text: string, llm: VoiceLlmSettings): Promise<string>;
	prepare(text: string): string;
	paste(target: string, text: string): boolean;
	polishEnabled(): boolean;
	onState(state: DictationState): void;
	onSettings?(): void;
	onError(message: string): void;
}

const defaultSettings = (): VoiceSettings => ({
	pttHotkey: 'Alt+Space',
	language: 'auto',
	techNormalize: true,
	inputDeviceId: '',
	llm: {
		enabled: false,
		baseUrl: '',
		model: '',
		allowRemote: false,
		resolveCommands: false,
		polishDictation: false,
		suggestCommands: false,
		suggestCommandsOrigin: '',
	},
});

const defaultDeps = (
	partial: Pick<
		DictationDeps,
		'paste' | 'polishEnabled' | 'onState' | 'onError'
	>,
): DictationDeps => ({
	loadSettings: () => invoke<SttSettingsView>('manager_stt_settings_get'),
	createCapture: (callbacks) => new SttAudioCapture(callbacks),
	transcribe: async (segment, settings) => {
		const res = await invoke<{ text: string }>('manager_stt_transcribe', {
			audioPcmB64: segment.pcm16Base64,
			sampleRate: segment.sampleRate,
			language: settings.language,
		});
		return res.text;
	},
	polish: async (text, llm) =>
		(await polishDictatedTextDetailed(text, { ...llm, polishDictation: true }))
			.text,
	prepare: (text) =>
		postProcessDictation(text, {
			selfCorrection: talkV4.settings.selfCorrection,
			smartFormat: talkV4.settings.smartFormat,
			dictionary: parseDictionary(talkV4.settings.dictionary),
		}),
	...partial,
});

export const createDictation = (
	deps: Pick<DictationDeps, 'paste' | 'polishEnabled' | 'onState' | 'onError'> &
		Partial<DictationDeps>,
) => {
	const d: DictationDeps = { ...defaultDeps(deps), ...deps };
	let settings: VoiceSettings = defaultSettings();
	let pressHotkey = settings.pttHotkey;
	let capture: CaptureLike | null = null;
	let held = false;
	let pressToken = 0;
	let pending = 0;
	let chain: Promise<void> = Promise.resolve();
	let last: DictationState = 'idle';

	const emit = () => {
		const next: DictationState = capture
			? 'recording'
			: pending > 0
				? 'transcribing'
				: 'idle';
		if (next === last) return;
		last = next;
		d.onState(next);
	};

	const load = async (): Promise<void> => {
		try {
			settings = { ...defaultSettings(), ...(await d.loadSettings()) };
			d.onSettings?.();
		} catch {
			return;
		}
	};

	const handleSegment = async (
		segment: CaptureSegment,
		target: string,
	): Promise<void> => {
		try {
			const raw = (await d.transcribe(segment, settings)).trim();
			if (!raw) return;
			let text = settings.techNormalize ? normalizeTechTerms(raw) : raw;
			text = d.prepare(text);
			if (text && d.polishEnabled() && llmConfigured(settings.llm)) {
				try {
					text = (await d.polish(text, settings.llm)) || text;
				} catch {
					// raw text is kept when polish fails
				}
			}
			d.paste(target, sanitizeDictation(text));
		} catch (error) {
			d.onError(String(error));
		}
	};

	const enqueue = (segment: CaptureSegment, target: string) => {
		pending += 1;
		emit();
		chain = chain
			.then(() => handleSegment(segment, target))
			.finally(() => {
				pending -= 1;
				emit();
			});
	};

	const start = async (target: string): Promise<void> => {
		if (held || capture) return;
		held = true;
		pressHotkey = settings.pttHotkey;
		const token = ++pressToken;
		await load();
		if (!held || token !== pressToken) return;
		const instance = d.createCapture({
			onLevel: () => undefined,
			onSegment: (segment) => {
				if (capture === instance) enqueue(segment, target);
			},
			onError: (reason) => {
				if (capture !== instance) return;
				capture = null;
				held = false;
				instance.stop();
				emit();
				d.onError(reason);
			},
		});
		capture = instance;
		emit();
		try {
			await instance.start(true, settings.inputDeviceId);
		} catch (error) {
			if (capture === instance) capture = null;
			instance.stop();
			held = false;
			emit();
			d.onError(String(error));
			return;
		}
		if (!held || token !== pressToken) end();
	};

	const end = (): void => {
		held = false;
		pressToken += 1;
		const instance = capture;
		if (!instance) return;
		instance.flushPtt();
		capture = null;
		instance.stop();
		emit();
	};

	return {
		start,
		end,
		load,
		hotkey: () => settings.pttHotkey,
		heldHotkey: () => (held ? pressHotkey : settings.pttHotkey),
		llmReady: () => llmConfigured(settings.llm),
		isHeld: () => held,
		dispose: end,
	};
};
