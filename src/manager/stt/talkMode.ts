import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { reactive, watch } from 'vue';
import type {
	OpenInAppApp,
	OpenInAppCommand,
	ResolvedOpenTarget,
} from '../openInApp';
import { speechString } from '../tts/prepareText';
import { speaker } from '../tts/speaker';
import {
	SttAudioCapture,
	enumerateAudioInputs,
	type CaptureSegment,
	type VadPresetName,
} from './audioCapture';
import {
	matchFocusPhrase,
	matchWakePhrase,
	parseCustomPhrases,
	routeVoiceInput,
	type RoomMatchCandidate,
	type VoiceCommand,
} from './commandRouter';
import {
	pickCodeBlock,
	pickMessage,
	stripMarkdown,
	type CopyCandidate,
} from './copyTargets';
import { insertAfterWord, insertAtCaret, splitLastSentence } from './draftEdit';
import { playTalkCue } from './talkCue';
import { CONFIRM_DELAY_OFF, talkV4 } from './talkV4Settings';
import {
	applySelfCorrection,
	parseDictionary,
	postProcessDictation,
	startsWithCorrectionMarker,
} from './textPipeline';
import { endpointOrigin } from './voiceEndpoint';
import {
	defaultVoiceLlmSettings,
	looksShortOrCommandLike,
	planWalkAction,
	polishDictatedTextDetailed,
	resolveAmbiguousCommandDetailed,
	summarizeForSpeech,
	type LlmCallKind,
	type LlmCallStatus,
	type LlmOutcome,
	type VoiceLlmSettings,
} from './voiceLlm';
import {
	confirmPrompt,
	createWalkDialog,
	isWalkExitPhrase,
	parseWalkPlan,
	type WalkDialog,
	type WalkHost,
	type WalkPlan,
	type WalkState,
} from './walkMode';

export type SttEngineKind = 'local' | 'cloud';
export type SttModelId =
	'tiny' | 'base' | 'small' | 'medium' | 'turbo' | 'gigaam';
export type SttLanguage = 'auto' | 'ru' | 'en';
export type SendMode = 'auto' | 'explicit';
export type PttHotkey = 'Alt+Space' | 'Ctrl+Shift+Space' | 'F9';

export type TalkBadge =
	| 'idle'
	| 'listening'
	| 'standby'
	| 'unfocused'
	| 'dictation'
	| 'command'
	| 'transcribing'
	| 'sent'
	| 'paused-tts'
	| 'muted'
	| 'confirm-stop';

export interface CloudSttSettings {
	baseUrl: string;
	model: string;
	allowRemote: boolean;
}

export interface SttSettings {
	engine: SttEngineKind;
	localModel: SttModelId;
	language: SttLanguage;
	sendMode: SendMode;
	autoReadReplies: boolean;
	techNormalize: boolean;
	pttHotkey: PttHotkey;
	wakePhrases: string;
	sleepPhrases: string;
	sendPhrases: string;
	allowBackgroundFocus: boolean;
	focusPhrases: string;
	inputDeviceId: string;
	denoiseEnabled: boolean;
	cloud: CloudSttSettings;
	llm: VoiceLlmSettings;
}

export type SttSettingsPatch = Partial<Omit<SttSettings, 'cloud' | 'llm'>> & {
	cloud?: Partial<CloudSttSettings>;
	llm?: Partial<VoiceLlmSettings>;
};

type SttPatchFn = (
	partial: SttSettingsPatch,
	keys?: { apiKey?: string; llmApiKey?: string },
) => Promise<boolean>;

export interface SttSettingsView extends SttSettings {
	hasApiKey: boolean;
	hasLlmApiKey: boolean;
}

export interface SttModelInfo {
	model: SttModelId;
	label: string;
	supported: boolean;
	installed: boolean;
	installing: boolean;
	sizeBytes: number;
	progress: number;
	error: string | null;
}

interface ProgressPayload {
	model: SttModelId;
	received: number;
	total: number;
}

interface TranscribeResponse {
	text: string;
	engine: string;
	durationMs: number;
}

export interface TalkActionHost {
	getRooms: () => RoomMatchCandidate[];
	getActiveRoomKey: () => string | null;
	getDraftText: () => string;
	setDraftText: (text: string) => void;
	sendDraft: () => void | Promise<void>;
	selectRoom: (roomKey: string) => void | Promise<void>;
	scrollBy: (direction: 'up' | 'down') => void;
	scrollTo: (edge: 'top' | 'bottom') => void;
	scrollMessage?: (direction: 'prev' | 'next') => void;
	startAutoScroll?: () => void;
	adjustAutoScroll?: (delta: number) => void;
	stopAutoScroll?: () => void;
	isAutoScrolling?: () => boolean;
	expandLast: () => void;
	closeModal: () => void;
	nextChat: (step: 1 | -1) => void;
	jumpChat?: (edge: 'first' | 'last') => void;
	nextUnread: () => void;
	nextQuestions: () => void;
	readAloud: () => void;
	showQuestions: () => void;
	dropAllQuestions: () => void;
	openArtifacts: () => void;
	stopAgent: (roomKey: string) => void;
	getCopyCandidates?: () => CopyCandidate[];
	copyToClipboard?: (text: string) => boolean | Promise<boolean>;
	resolveOpenTarget?: (cmd: OpenInAppCommand) => ResolvedOpenTarget;
	runOpenTarget?: (
		target: Extract<ResolvedOpenTarget, { ok: true }>,
		app: OpenInAppApp,
		scope: 'file' | 'folder' | 'this' | null,
	) => Promise<boolean>;
	replyToFragment?: (query: string) => boolean;
	createRoutine?: (input: {
		title: string;
		date: string;
		time: string;
	}) => Promise<boolean>;
	walk?: {
		listChats: () => string;
		threadText: (roomKey: string) => string;
		sendToRoom: (roomKey: string, text: string) => Promise<boolean>;
	};
	showNumbers?: () => number;
	hideNumbers?: () => void;
	refreshNumbers?: () => void;
	numberAction?: (
		action: 'open' | 'reply' | 'copy',
		n: number,
	) => Promise<'ok' | 'missing' | 'unsupported'>;
}

const PROGRESS_EVENT = 'manager://stt-progress';
const CANCELLED = /cancel/i;
const TTS_COOLDOWN_MS = 450;
export const AUTO_SEND_MS = 1800;
export const PENDING_ACTION_MS = 3000;
const confirmDelayOff = (): boolean =>
	talkV4.settings.confirmDelayMs === CONFIRM_DELAY_OFF;
const pendingActionDurationMs = (): number =>
	talkV4.settings.confirmDelayMs || PENDING_ACTION_MS;
const autoSendDurationMs = (): number =>
	talkV4.settings.confirmDelayMs || AUTO_SEND_MS;
const AUTO_SEND_TICK_MS = 60;
const CONFIRM_TIMEOUT_MS = 10_000;
const SENT_BADGE_MS = 1600;
const BAR_COUNT = 12;
const NOTICE_MS = 2200;
const WALK_DETAIL_CHARS = 160;
const RESCUE_MIN_WORDS = 5;
const NUMBERS_REFRESH_MS = 450;
const THUD_MIN_MS = 2000;
const THUD_COOLDOWN_MS = 4000;
const BARGE_IN_RMS = 0.05;
const BARGE_IN_SUSTAIN_MS = 350;

export type PendingActionKind =
	| 'send'
	| 'clear-draft'
	| 'delete-last-paragraph'
	| 'switch-room'
	| 'open-artifacts'
	| 'open-in-app'
	| 'create-routine';

export const defaultSttSettings = (): SttSettings => ({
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
	denoiseEnabled: false,
	cloud: {
		baseUrl: '',
		model: 'whisper-1',
		allowRemote: false,
	},
	llm: defaultVoiceLlmSettings(),
});

const createSttSettingsStore = () => {
	const store = reactive({
		settings: defaultSttSettings(),
		hasApiKey: false,
		hasLlmApiKey: false,
		loaded: false,
		saving: false,
		saveError: null as string | null,
		patch: null as unknown as SttPatchFn,
		clearApiKey: null as unknown as () => Promise<boolean>,
		clearLlmApiKey: null as unknown as () => Promise<boolean>,
		async load(): Promise<void> {
			try {
				const view = await invoke<SttSettingsView>('manager_stt_settings_get');
				applyView(view);
			} catch {
				// Non-desktop or unavailable backend keeps defaults
			} finally {
				store.loaded = true;
			}
		},
		async save(
			next: SttSettings,
			apiKey?: string | null,
			llmApiKey?: string | null,
		): Promise<boolean> {
			store.saving = true;
			store.saveError = null;
			try {
				const payload: Record<string, unknown> = { ...next };
				if (apiKey !== undefined && apiKey !== null) {
					payload.apiKey = apiKey;
				}
				if (llmApiKey !== undefined && llmApiKey !== null) {
					payload.llmApiKey = llmApiKey;
				}
				const view = await invoke<SttSettingsView>('manager_stt_settings_set', {
					input: payload,
				});
				applyView(view);
				return true;
			} catch (e) {
				store.saveError = String(e);
				return false;
			} finally {
				store.saving = false;
			}
		},
	});

	const llmOrigin = (l: VoiceLlmSettings): string | null =>
		l.builtinModel ? 'builtin' : endpointOrigin(l.baseUrl);

	let queue: Promise<unknown> = Promise.resolve();

	store.patch = (
		partial: SttSettingsPatch,
		keys?: { apiKey?: string; llmApiKey?: string },
	): Promise<boolean> => {
		const run = queue.then(async () => {
			if (!store.loaded) await store.load();
			const base = store.settings;
			const llm = { ...base.llm, ...(partial.llm ?? {}) };
			const endpointMoved = llmOrigin(llm) !== llmOrigin(base.llm);
			if (endpointMoved && partial.llm?.suggestCommands === undefined) {
				llm.suggestCommands = false;
				llm.suggestCommandsOrigin = '';
			}
			const next: SttSettings = {
				...base,
				...partial,
				cloud: { ...base.cloud, ...(partial.cloud ?? {}) },
				llm,
			};
			return store.save(next, keys?.apiKey, keys?.llmApiKey);
		});
		queue = run.catch(() => undefined);
		return run;
	};
	store.clearApiKey = (): Promise<boolean> => store.patch({}, { apiKey: '' });
	store.clearLlmApiKey = (): Promise<boolean> =>
		store.patch({}, { llmApiKey: '' });

	const applyView = (view: SttSettingsView): void => {
		const { hasApiKey, hasLlmApiKey, ...rest } = view;
		const defaults = defaultSttSettings();
		store.settings = {
			...defaults,
			...rest,
			cloud: { ...defaults.cloud, ...(rest.cloud ?? {}) },
			llm: { ...defaults.llm, ...(rest.llm ?? {}) },
			wakePhrases: typeof rest.wakePhrases === 'string' ? rest.wakePhrases : '',
			sleepPhrases:
				typeof rest.sleepPhrases === 'string' ? rest.sleepPhrases : '',
			sendPhrases: typeof rest.sendPhrases === 'string' ? rest.sendPhrases : '',
			allowBackgroundFocus: Boolean(rest.allowBackgroundFocus),
			focusPhrases:
				typeof rest.focusPhrases === 'string' ? rest.focusPhrases : '',
			inputDeviceId:
				typeof rest.inputDeviceId === 'string' ? rest.inputDeviceId : '',
			denoiseEnabled: Boolean(rest.denoiseEnabled),
		};
		store.hasApiKey = hasApiKey;
		store.hasLlmApiKey = Boolean(hasLlmApiKey);
	};

	return store;
};

export const sttSettings = createSttSettingsStore();

const createSttModelsStore = () => {
	const store = reactive({
		items: [] as SttModelInfo[],
		loaded: false,
		async refresh(): Promise<void> {
			try {
				const raw =
					await invoke<Array<Omit<SttModelInfo, 'progress' | 'error'>>>(
						'manager_stt_models',
					);
				const prevByModel = new Map(store.items.map((m) => [m.model, m]));
				store.items = raw.map((m) => {
					const prev = prevByModel.get(m.model);
					return {
						...m,
						progress: m.installing ? (prev?.progress ?? 0) : 0,
						error: prev?.error ?? null,
					};
				});
			} catch {
				store.items = [];
			} finally {
				store.loaded = true;
			}
		},
		async install(model: SttModelId): Promise<void> {
			const item = store.items.find((m) => m.model === model);
			if (item?.installing) return;
			if (item) {
				item.installing = true;
				item.progress = 0;
				item.error = null;
			}
			const unlisten = await listen<ProgressPayload>(PROGRESS_EVENT, (e) => {
				if (e.payload.model !== model) return;
				const target = store.items.find((m) => m.model === model);
				if (!target) return;
				target.progress =
					e.payload.total > 0 ? e.payload.received / e.payload.total : 0;
			}).catch(() => undefined);
			try {
				await invoke('manager_stt_install', { model });
			} catch (e) {
				const reason = String(e);
				const target = store.items.find((m) => m.model === model);
				if (target && !CANCELLED.test(reason)) target.error = reason;
			} finally {
				unlisten?.();
				await store.refresh();
			}
		},
		async cancel(model: SttModelId): Promise<void> {
			try {
				await invoke('manager_stt_cancel_install', { model });
			} catch (e) {
				const target = store.items.find((m) => m.model === model);
				if (target) target.error = String(e);
			}
			await store.refresh();
		},
		async remove(model: SttModelId): Promise<void> {
			try {
				await invoke('manager_stt_remove', { model });
			} catch (e) {
				const target = store.items.find((m) => m.model === model);
				if (target) target.error = String(e);
			}
			await store.refresh();
		},
		isReady(model: SttModelId): boolean {
			const item = store.items.find((m) => m.model === model);
			return Boolean(item?.supported && item.installed);
		},
	});
	return store;
};

export const sttModels = createSttModelsStore();

const DENOISER_PROGRESS_EVENT = 'manager://stt-denoiser-progress';

export interface DenoiserModelInfo {
	model: string;
	label: string;
	supported: boolean;
	installed: boolean;
	installing: boolean;
	sizeBytes: number;
	progress: number;
	error: string | null;
}

const createSttDenoiserStore = () => {
	const store = reactive({
		info: {
			model: 'dpdfnet-baseline',
			label: 'DPDFNet',
			supported: true,
			installed: false,
			installing: false,
			sizeBytes: 8_791_035,
			progress: 0,
			error: null as string | null,
		} as DenoiserModelInfo,
		loaded: false,
		async refresh(): Promise<void> {
			try {
				const raw = await invoke<Omit<DenoiserModelInfo, 'progress' | 'error'>>(
					'manager_stt_denoiser_status',
				);
				store.info = {
					...raw,
					progress: raw.installing ? store.info.progress : 0,
					error: store.info.error,
				};
			} catch {
				store.info = {
					...store.info,
					supported: false,
					installed: false,
					installing: false,
				};
			} finally {
				store.loaded = true;
			}
		},
		async install(): Promise<void> {
			if (store.info.installing) return;
			store.info.installing = true;
			store.info.progress = 0;
			store.info.error = null;
			const unlisten = await listen<ProgressPayload>(
				DENOISER_PROGRESS_EVENT,
				(e) => {
					store.info.progress =
						e.payload.total > 0 ? e.payload.received / e.payload.total : 0;
				},
			).catch(() => undefined);
			try {
				await invoke('manager_stt_denoiser_install');
			} catch (e) {
				const reason = String(e);
				if (!CANCELLED.test(reason)) store.info.error = reason;
			} finally {
				unlisten?.();
				await store.refresh();
			}
		},
		async cancel(): Promise<void> {
			try {
				await invoke('manager_stt_denoiser_cancel_install');
			} catch (e) {
				store.info.error = String(e);
			}
			await store.refresh();
		},
		async remove(): Promise<void> {
			try {
				await invoke('manager_stt_denoiser_remove');
			} catch (e) {
				store.info.error = String(e);
			}
			await store.refresh();
		},
	});
	return store;
};

export const sttDenoiser = createSttDenoiserStore();

const createTalkModeController = () => {
	let capture: SttAudioCapture | null = null;
	let host: TalkActionHost | null = null;
	let sessionGen = 0;
	let roomGen = 0;
	let standbyGen = 0;
	let focusGen = 0;
	let pttPressToken = 0;
	let pttHeld = false;
	let segmentQueue: Array<{
		segment: CaptureSegment;
		gen: number;
		roomGen: number;
		standbyGen: number;
		capturedRoomKey: string | null;
		fromPtt: boolean;
		capturedFocused: boolean;
		startedAt: number;
	}> = [];
	let drainingQueue = false;
	let ttsCooldownTimer: ReturnType<typeof setTimeout> | null = null;
	let autoSendTimer: ReturnType<typeof setInterval> | null = null;
	let pendingActionTimer: ReturnType<typeof setInterval> | null = null;
	let pendingActionRunner: (() => void | Promise<void>) | null = null;
	let pendingOnCancel: (() => void) | null = null;
	let pendingActionEndsAt = 0;
	let pendingActionTotalMs = PENDING_ACTION_MS;
	let autoSendTotalMs = AUTO_SEND_MS;
	let pendingActionDraftGuard: {
		roomKey: string | null;
		draftText: string;
	} | null = null;
	let confirmTimer: ReturnType<typeof setTimeout> | null = null;
	let sentBadgeTimer: ReturnType<typeof setTimeout> | null = null;
	let autoSendSnapshot: {
		roomKey: string;
		draftText: string;
		gen: number;
		endsAt: number;
	} | null = null;
	let undoStack: string[] = [];

	const state = reactive({
		active: false,
		pttActive: false,
		muted: false,
		standby: false,
		windowFocused:
			typeof document !== 'undefined' && typeof document.hasFocus === 'function'
				? document.hasFocus()
				: true,
		pausedByTts: false,
		speaking: false,
		transcribing: false,
		badge: 'idle' as TalkBadge,
		level: 0,
		bars: Array<number>(BAR_COUNT).fill(0),
		lastTranscript: '',
		lastAction: '',
		error: null as string | null,
		autoSendProgress: 0,
		autoSendRemainingMs: 0,
		pendingActionKind: null as PendingActionKind | null,
		pendingActionTarget: '',
		pendingActionProgress: 0,
		pendingActionRemainingMs: 0,
		pendingConfirmRoomKey: null as string | null,
		helpOpen: false,
		notice: '',
		rescueText: '',
		numbersActive: false,
		walkActive: false,
		walkState: 'idle' as WalkState,
		llmStatus: null as LlmCallStatus | null,
	});
	let polishUndo: { afterDraft: string; rawDraft: string } | null = null;

	const recordLlm = (
		kind: LlmCallKind,
		r: { outcome: LlmOutcome | 'skipped'; ms: number },
		detail?: string,
	): void => {
		if (r.outcome === 'skipped') return;
		state.llmStatus = { kind, outcome: r.outcome, ms: r.ms, detail };
	};
	let rescueRoomKey: string | null = null;
	let voiceCaret: number | null = null;
	let caretDraft: string | null = null;
	let noticeTimer: ReturnType<typeof setTimeout> | null = null;

	const showNotice = (text: string): void => {
		if (noticeTimer) clearTimeout(noticeTimer);
		state.notice = text;
		noticeTimer = setTimeout(() => {
			noticeTimer = null;
			state.notice = '';
		}, NOTICE_MS);
	};

	const clearRescue = (): void => {
		state.rescueText = '';
		rescueRoomKey = null;
	};

	let lastThudAt = 0;

	const vadPreset = (): VadPresetName =>
		talkV4.settings.quietWhisper ? 'whisper' : 'normal';

	const resetVoiceCaret = (): void => {
		voiceCaret = null;
		caretDraft = null;
	};

	const activeCaret = (draft: string): number | null => {
		if (voiceCaret === null) return null;
		if (caretDraft !== draft) {
			resetVoiceCaret();
			return null;
		}
		return Math.min(voiceCaret, draft.length);
	};

	const clearTtsCooldown = (): void => {
		if (ttsCooldownTimer) {
			clearTimeout(ttsCooldownTimer);
			ttsCooldownTimer = null;
		}
	};

	const clearSentBadgeTimer = (): void => {
		if (sentBadgeTimer) {
			clearTimeout(sentBadgeTimer);
			sentBadgeTimer = null;
		}
	};

	const cancelAutoSend = (): void => {
		if (autoSendTimer) {
			clearInterval(autoSendTimer);
			autoSendTimer = null;
		}
		autoSendSnapshot = null;
		state.autoSendProgress = 0;
		state.autoSendRemainingMs = 0;
	};

	const clearPendingActionState = (playCancelCue = false): void => {
		if (pendingActionTimer) {
			clearInterval(pendingActionTimer);
			pendingActionTimer = null;
		}
		const hadPending = state.pendingActionKind !== null;
		const onCancel = pendingOnCancel;
		pendingOnCancel = null;
		pendingActionRunner = null;
		pendingActionEndsAt = 0;
		pendingActionDraftGuard = null;
		state.pendingActionKind = null;
		state.pendingActionTarget = '';
		state.pendingActionProgress = 0;
		state.pendingActionRemainingMs = 0;
		if (playCancelCue && hadPending) {
			playTalkCue('cancel');
		}
		if (hadPending) onCancel?.();
	};

	const cancelPendingAction = (): void => {
		clearPendingActionState(true);
	};

	const isPendingDraftValid = (): boolean => {
		if (!pendingActionDraftGuard) return true;
		if (!host) return false;
		return (
			host.getActiveRoomKey() === pendingActionDraftGuard.roomKey &&
			host.getDraftText() === pendingActionDraftGuard.draftText
		);
	};

	const executePendingActionNow = (): void => {
		if (!isPendingDraftValid()) {
			clearPendingActionState(false);
			return;
		}
		const runner = pendingActionRunner;
		pendingOnCancel = null;
		clearPendingActionState(false);
		if (!runner) return;
		playTalkCue('confirm');
		void runner();
	};

	const schedulePendingAction = (
		kind: PendingActionKind,
		target: string,
		runner: () => void | Promise<void>,
	): void => {
		cancelAutoSend();
		clearPendingActionState(false);
		if (confirmDelayOff()) {
			void Promise.resolve(runner());
			return;
		}
		const gen = sessionGen;
		const rGen = roomGen;
		const sGen = standbyGen;
		pendingActionRunner = runner;
		pendingActionTotalMs = pendingActionDurationMs();
		pendingActionEndsAt = Date.now() + pendingActionTotalMs;
		pendingActionDraftGuard =
			kind === 'send' ||
			kind === 'clear-draft' ||
			kind === 'delete-last-paragraph'
				? {
						roomKey: host?.getActiveRoomKey() ?? null,
						draftText: host?.getDraftText() ?? '',
					}
				: null;
		state.pendingActionKind = kind;
		state.pendingActionTarget = target;
		state.pendingActionRemainingMs = pendingActionTotalMs;
		state.pendingActionProgress = 1;
		playTalkCue('pending');
		pendingActionTimer = setInterval(() => {
			if (
				!pendingActionRunner ||
				gen !== sessionGen ||
				rGen !== roomGen ||
				sGen !== standbyGen ||
				!state.active ||
				state.muted ||
				state.standby ||
				!isPendingDraftValid()
			) {
				clearPendingActionState(false);
				return;
			}
			const left = Math.max(0, pendingActionEndsAt - Date.now());
			state.pendingActionRemainingMs = left;
			state.pendingActionProgress = left / pendingActionTotalMs;
			if (left === 0) {
				executePendingActionNow();
			}
		}, AUTO_SEND_TICK_MS);
	};

	const clearPendingConfirm = (): void => {
		if (confirmTimer) {
			clearTimeout(confirmTimer);
			confirmTimer = null;
		}
		state.pendingConfirmRoomKey = null;
		refreshBadge();
	};

	const refreshBadge = (): void => {
		if (!state.active && !state.pttActive) {
			state.badge = 'idle';
			return;
		}
		if (state.pendingConfirmRoomKey) {
			state.badge = 'confirm-stop';
			return;
		}
		if (state.pausedByTts && !state.pttActive) {
			state.badge = 'paused-tts';
			return;
		}
		if (state.muted && !state.pttActive) {
			state.badge = 'muted';
			return;
		}
		if (!state.windowFocused && !state.pttActive) {
			state.badge = 'unfocused';
			return;
		}
		if (state.standby && !state.pttActive) {
			state.badge = 'standby';
			return;
		}
		if (state.transcribing) {
			state.badge = 'transcribing';
			return;
		}
		if (state.speaking || state.pttActive) {
			state.badge = 'dictation';
			return;
		}
		state.badge = 'listening';
	};

	const syncCapturePause = (): void => {
		const shouldPause = !state.pttActive && (state.muted || state.pausedByTts);
		capture?.setPaused(shouldPause);
		refreshBadge();
	};

	const handleTtsState = (isSpeaking: boolean): void => {
		clearTtsCooldown();
		if (isSpeaking) {
			if (state.pttActive || pttHeld) {
				capture?.setBargeInMonitor(null);
				speaker.stop();
				return;
			}
			state.pausedByTts = true;
			cancelAutoSend();
			capture?.setBargeInMonitor(
				talkV4.settings.bargeIn &&
					!state.walkActive &&
					state.windowFocused &&
					!state.muted &&
					!state.standby
					? { thresholdRms: BARGE_IN_RMS, sustainMs: BARGE_IN_SUSTAIN_MS }
					: null,
			);
			syncCapturePause();
			return;
		}
		if (!state.pausedByTts) return;
		const gen = sessionGen;
		ttsCooldownTimer = setTimeout(() => {
			ttsCooldownTimer = null;
			if (gen !== sessionGen || speaker.speakingId !== null) return;
			state.pausedByTts = false;
			capture?.setBargeInMonitor(null);
			syncCapturePause();
		}, TTS_COOLDOWN_MS);
	};

	watch(
		() => talkV4.settings.quietWhisper,
		() => {
			capture?.setVadPreset(vadPreset());
		},
	);

	watch(
		() => speaker.speakingId !== null,
		(isSpeaking) => {
			handleTtsState(isSpeaking);
		},
	);

	const startAutoSendCountdown = (): void => {
		cancelAutoSend();
		if (
			!host ||
			!state.active ||
			state.standby ||
			sttSettings.settings.sendMode !== 'auto'
		) {
			return;
		}
		const roomKey = host.getActiveRoomKey();
		const draftText = host.getDraftText();
		if (!roomKey || !draftText.trim()) return;
		if (confirmDelayOff()) {
			executeSend();
			return;
		}
		const gen = sessionGen;
		autoSendTotalMs = autoSendDurationMs();
		const endsAt = Date.now() + autoSendTotalMs;
		autoSendSnapshot = { roomKey, draftText, gen, endsAt };
		state.autoSendRemainingMs = autoSendTotalMs;
		state.autoSendProgress = 1;
		autoSendTimer = setInterval(() => {
			if (
				!autoSendSnapshot ||
				!host ||
				autoSendSnapshot.gen !== sessionGen ||
				!state.active ||
				state.muted ||
				state.standby ||
				state.pausedByTts ||
				host.getActiveRoomKey() !== autoSendSnapshot.roomKey ||
				host.getDraftText() !== autoSendSnapshot.draftText
			) {
				cancelAutoSend();
				return;
			}
			const left = Math.max(0, autoSendSnapshot.endsAt - Date.now());
			state.autoSendRemainingMs = left;
			state.autoSendProgress = left / autoSendTotalMs;
			if (left === 0) {
				cancelAutoSend();
				executeSend();
			}
		}, AUTO_SEND_TICK_MS);
	};

	const executeSend = (): void => {
		if (!host) return;
		if (!host.getDraftText().trim()) return;
		undoStack = [];
		polishUndo = null;
		void host.sendDraft();
		state.badge = 'sent';
		clearSentBadgeTimer();
		sentBadgeTimer = setTimeout(() => {
			sentBadgeTimer = null;
			refreshBadge();
		}, SENT_BADGE_MS);
	};

	const prepareDictation = (
		text: string,
		selfCorrection = talkV4.settings.selfCorrection,
	): string =>
		postProcessDictation(text, {
			selfCorrection,
			smartFormat: talkV4.settings.smartFormat,
			dictionary: parseDictionary(talkV4.settings.dictionary),
		});

	const commitDictation = (text: string): void => {
		if (
			host &&
			talkV4.settings.selfCorrection &&
			startsWithCorrectionMarker(text)
		) {
			const cur = host.getDraftText();
			if (cur.trim() && activeCaret(cur) === null) {
				const { head, tail } = splitLastSentence(cur);
				const joined = `${tail}, ${text}`;
				const corrected = applySelfCorrection(joined);
				if (corrected !== joined.trim()) {
					undoStack.push(cur);
					if (undoStack.length > 20) undoStack.shift();
					host.setDraftText(head + prepareDictation(corrected, false));
					return;
				}
			}
		}
		appendToDraft(prepareDictation(text));
	};

	const appendToDraft = (text: string, raw = false): void => {
		if (!host) return;
		const piece = raw ? text : text.trim();
		if (raw ? !piece : !piece.trim()) return;
		if (pendingActionDraftGuard) clearPendingActionState(false);
		const prev = host.getDraftText();
		if (raw && !prev.trim()) return;
		undoStack.push(prev);
		if (undoStack.length > 20) undoStack.shift();
		const caret = activeCaret(prev);
		const edit = insertAtCaret(prev, caret, piece, raw);
		host.setDraftText(edit.text);
		if (caret === null) {
			resetVoiceCaret();
		} else {
			voiceCaret = edit.caret;
			caretDraft = edit.text;
		}
	};

	const enterStandby = (): void => {
		walkOff('user');
		if (!state.active || state.standby) return;
		standbyGen += 1;
		segmentQueue = [];
		capture?.discardPending();
		cancelAutoSend();
		clearPendingActionState(false);
		clearPendingConfirm();
		clearSentBadgeTimer();
		state.muted = false;
		capture?.setBargeInMonitor(null);
		state.standby = true;
		state.lastAction = 'sleep';
		playTalkCue('sleep');
		syncCapturePause();
	};

	const wakeFromStandby = (): void => {
		if (!state.active || !state.standby) return;
		standbyGen += 1;
		segmentQueue = [];
		capture?.discardPending();
		state.standby = false;
		clearRescue();
		state.lastAction = 'wake';
		if (!state.muted) playTalkCue('wake');
		syncCapturePause();
	};

	let dictationChain: Promise<unknown> = Promise.resolve();
	let polishWaiting = 0;
	let polishRunning = 0;

	const commitPolishedDictation = (
		text: string,
		capturedRoomKey: string | null,
		fromPtt: boolean,
		capturedFocusGen: number,
	): Promise<boolean> => {
		const gens = { gen: sessionGen, rGen: roomGen, sGen: standbyGen };
		polishWaiting += 1;
		const run = dictationChain.then(() => {
			polishWaiting -= 1;
			return commitPolishedDictationNow(
				text,
				capturedRoomKey,
				fromPtt,
				capturedFocusGen,
				gens,
			);
		});
		dictationChain = run.catch(() => undefined);
		return run;
	};

	const commitPolishedDictationNow = async (
		text: string,
		capturedRoomKey: string | null,
		fromPtt: boolean,
		capturedFocusGen: number,
		gens: { gen: number; rGen: number; sGen: number },
	): Promise<boolean> => {
		const stale = (): boolean =>
			!host ||
			gens.gen !== sessionGen ||
			gens.rGen !== roomGen ||
			gens.sGen !== standbyGen ||
			(!fromPtt && (capturedFocusGen !== focusGen || !state.windowFocused)) ||
			capturedRoomKey !== host.getActiveRoomKey();
		if (stale()) return false;
		const llm = sttSettings.settings.llm;
		const eligible =
			llm.enabled &&
			llm.polishDictation &&
			llmReady() &&
			segmentQueue.length === 0 &&
			!(talkV4.settings.selfCorrection && startsWithCorrectionMarker(text));
		if (!eligible) {
			commitDictation(text);
			return true;
		}
		polishRunning += 1;
		let result;
		try {
			result = await polishDictatedTextDetailed(text, llm);
		} finally {
			polishRunning -= 1;
		}
		if (stale() || !host) return false;
		recordLlm('polish', result);
		commitDictation(result.text);
		if (result.outcome === 'ok' && result.text !== text) {
			const after = host.getDraftText();
			const polishedPiece = prepareDictation(result.text).trim();
			const rawPiece = prepareDictation(text).trim();
			const idx = polishedPiece ? after.lastIndexOf(polishedPiece) : -1;
			polishUndo =
				idx >= 0 && rawPiece
					? {
							afterDraft: after,
							rawDraft:
								after.slice(0, idx) +
								rawPiece +
								after.slice(idx + polishedPiece.length),
						}
					: null;
		}
		return true;
	};

	const executeCommand = async (
		cmd: VoiceCommand,
		capturedRoomKey: string | null,
		fromPtt = false,
		capturedFocusGen = focusGen,
	): Promise<void> => {
		if (!host) return;
		if (!fromPtt && (capturedFocusGen !== focusGen || !state.windowFocused)) {
			return;
		}
		const currentRoomKey = host.getActiveRoomKey();
		if (capturedRoomKey !== currentRoomKey) {
			return;
		}
		if (state.numbersActive && cmd.kind.startsWith('scroll')) {
			setTimeout(() => host?.refreshNumbers?.(), NUMBERS_REFRESH_MS);
		}
		if (cmd.kind !== 'dictate') {
			state.badge = 'command';
		}

		switch (cmd.kind) {
			case 'scroll-down':
				cancelAutoSend();
				host.scrollBy('down');
				state.lastAction = 'scroll-down';
				break;
			case 'scroll-up':
				cancelAutoSend();
				host.scrollBy('up');
				state.lastAction = 'scroll-up';
				break;
			case 'scroll-bottom':
				cancelAutoSend();
				host.scrollTo('bottom');
				state.lastAction = 'scroll-bottom';
				break;
			case 'scroll-top':
				cancelAutoSend();
				host.scrollTo('top');
				state.lastAction = 'scroll-top';
				break;
			case 'scroll-prev-message':
				cancelAutoSend();
				host.scrollMessage?.('prev');
				state.lastAction = 'scroll-prev-message';
				break;
			case 'scroll-next-message':
				cancelAutoSend();
				host.scrollMessage?.('next');
				state.lastAction = 'scroll-next-message';
				break;
			case 'auto-scroll-start':
				cancelAutoSend();
				host.startAutoScroll?.();
				state.lastAction = 'auto-scroll-start';
				break;
			case 'auto-scroll-faster':
				cancelAutoSend();
				host.adjustAutoScroll?.(1);
				state.lastAction = 'auto-scroll-faster';
				break;
			case 'auto-scroll-slower':
				cancelAutoSend();
				host.adjustAutoScroll?.(-1);
				state.lastAction = 'auto-scroll-slower';
				break;
			case 'auto-scroll-stop':
				cancelAutoSend();
				host.stopAutoScroll?.();
				state.lastAction = 'auto-scroll-stop';
				break;
			case 'expand-last':
				cancelAutoSend();
				host.expandLast();
				state.lastAction = 'expand-last';
				break;
			case 'close-modal':
				cancelAutoSend();
				state.helpOpen = false;
				clearPendingConfirm();
				host.closeModal();
				state.lastAction = 'close-modal';
				break;
			case 'next-chat':
				cancelAutoSend();
				clearPendingConfirm();
				host.nextChat(1);
				state.lastAction = 'next-chat';
				break;
			case 'prev-chat':
				cancelAutoSend();
				clearPendingConfirm();
				host.nextChat(-1);
				state.lastAction = 'prev-chat';
				break;
			case 'first-chat':
				cancelAutoSend();
				clearPendingConfirm();
				host.jumpChat?.('first');
				state.lastAction = 'first-chat';
				break;
			case 'last-chat':
				cancelAutoSend();
				clearPendingConfirm();
				host.jumpChat?.('last');
				state.lastAction = 'last-chat';
				break;
			case 'next-unread':
				cancelAutoSend();
				clearPendingConfirm();
				host.nextUnread();
				state.lastAction = 'next-unread';
				break;
			case 'next-questions':
				cancelAutoSend();
				clearPendingConfirm();
				host.nextQuestions();
				state.lastAction = 'next-questions';
				break;
			case 'switch-room':
				cancelAutoSend();
				clearPendingConfirm();
				if (state.active) {
					schedulePendingAction('switch-room', cmd.roomTitle, () =>
						host?.selectRoom(cmd.roomKey),
					);
				} else {
					await host.selectRoom(cmd.roomKey);
				}
				state.lastAction = `switch:${cmd.roomTitle}`;
				break;
			case 'room-not-found':
				cancelAutoSend();
				state.error = cmd.ambiguous
					? `ambiguous-room:${cmd.query}`
					: `room-not-found:${cmd.query}`;
				break;
			case 'combo-say': {
				cancelAutoSend();
				clearPendingConfirm();
				const genBefore = sessionGen;
				await host.selectRoom(cmd.roomKey);
				if (
					genBefore !== sessionGen ||
					host.getActiveRoomKey() !== cmd.roomKey
				) {
					return;
				}
				appendToDraft(cmd.text);
				state.lastAction = `combo:${cmd.roomTitle}`;
				if (state.active && sttSettings.settings.sendMode === 'auto') {
					startAutoSendCountdown();
				}
				break;
			}
			case 'send':
				cancelAutoSend();
				executeSend();
				state.lastAction = 'send';
				break;
			case 'clear-draft':
				cancelAutoSend();
				if (state.active && host.getDraftText().trim()) {
					schedulePendingAction('clear-draft', '', () => {
						if (host?.getDraftText()) {
							undoStack.push(host.getDraftText());
							if (undoStack.length > 20) undoStack.shift();
						}
						host?.setDraftText('');
					});
				} else {
					if (host.getDraftText()) {
						undoStack.push(host.getDraftText());
						if (undoStack.length > 20) undoStack.shift();
					}
					host.setDraftText('');
				}
				state.lastAction = 'clear-draft';
				break;
			case 'delete-last-sentence': {
				cancelAutoSend();
				const draft = host.getDraftText();
				if (draft) {
					undoStack.push(draft);
					if (undoStack.length > 20) undoStack.shift();
					host.setDraftText(trimLastSentence(draft));
				}
				state.lastAction = 'delete-last-sentence';
				break;
			}
			case 'delete-last-paragraph': {
				cancelAutoSend();
				const draft = host.getDraftText();
				if (draft) {
					if (state.active && draft.trim()) {
						schedulePendingAction('delete-last-paragraph', '', () => {
							const cur = host?.getDraftText() ?? '';
							if (!cur) return;
							undoStack.push(cur);
							if (undoStack.length > 20) undoStack.shift();
							host?.setDraftText(trimLastParagraph(cur));
						});
					} else {
						undoStack.push(draft);
						if (undoStack.length > 20) undoStack.shift();
						host.setDraftText(trimLastParagraph(draft));
					}
				}
				state.lastAction = 'delete-last-paragraph';
				break;
			}
			case 'polish-draft': {
				cancelAutoSend();
				const draft = host.getDraftText();
				if (draft.trim()) {
					const gen = sessionGen;
					const rGen = roomGen;
					const sGen = standbyGen;
					const result = await polishDictatedTextDetailed(
						draft,
						sttSettings.settings.llm,
					);
					recordLlm('polish', result);
					const polished = result.text;
					if (
						gen !== sessionGen ||
						rGen !== roomGen ||
						sGen !== standbyGen ||
						(!fromPtt &&
							(capturedFocusGen !== focusGen || !state.windowFocused)) ||
						host.getDraftText() !== draft
					) {
						break;
					}
					undoStack.push(draft);
					if (undoStack.length > 20) undoStack.shift();
					host.setDraftText(polished);
				}
				state.lastAction = 'polish-draft';
				break;
			}
			case 'rewrite':
				cancelAutoSend();
				if (host.getDraftText()) {
					undoStack.push(host.getDraftText());
					if (undoStack.length > 20) undoStack.shift();
				}
				host.setDraftText('');
				state.lastAction = 'rewrite';
				break;
			case 'replace-draft': {
				cancelAutoSend();
				const cur = host.getDraftText();
				const idx = cur.toLowerCase().indexOf(cmd.from.toLowerCase());
				if (idx < 0) {
					state.error = `replace-not-found:${cmd.from}`;
					break;
				}
				undoStack.push(cur);
				if (undoStack.length > 20) undoStack.shift();
				const next =
					cur.slice(0, idx) + cmd.to + cur.slice(idx + cmd.from.length);
				host.setDraftText(next);
				state.lastAction = 'replace-draft';
				break;
			}
			case 'undo-last':
				cancelAutoSend();
				if (polishUndo && host.getDraftText() === polishUndo.afterDraft) {
					host.setDraftText(polishUndo.rawDraft);
					polishUndo = null;
				} else if (undoStack.length > 0) {
					polishUndo = null;
					host.setDraftText(undoStack.pop() ?? '');
				}
				state.lastAction = 'undo-last';
				break;
			case 'cancel': {
				const hadPendingAction = state.pendingActionKind !== null;
				const hadCountdown = autoSendSnapshot !== null;
				const hadConfirm = state.pendingConfirmRoomKey !== null;
				cancelPendingAction();
				cancelAutoSend();
				clearPendingConfirm();
				if (
					!hadPendingAction &&
					!hadCountdown &&
					!hadConfirm &&
					sttSettings.settings.sendMode === 'explicit' &&
					host.getDraftText().trim()
				) {
					undoStack.push(host.getDraftText());
					if (undoStack.length > 20) undoStack.shift();
					host.setDraftText('');
				}
				state.lastAction = 'cancel';
				break;
			}
			case 'read-aloud':
				cancelAutoSend();
				host.readAloud();
				state.lastAction = 'read-aloud';
				break;
			case 'stop-speaking':
				speaker.stop();
				state.lastAction = 'stop-speaking';
				break;
			case 'show-questions':
				cancelAutoSend();
				host.showQuestions();
				state.lastAction = 'show-questions';
				break;
			case 'drop-all-questions':
				cancelAutoSend();
				host.dropAllQuestions();
				state.lastAction = 'drop-all-questions';
				break;
			case 'open-artifacts':
				cancelAutoSend();
				if (state.active) {
					schedulePendingAction('open-artifacts', '', () =>
						host?.openArtifacts(),
					);
				} else {
					host.openArtifacts();
				}
				state.lastAction = 'open-artifacts';
				break;
			case 'stop-agent':
				cancelAutoSend();
				if (currentRoomKey) {
					state.pendingConfirmRoomKey = currentRoomKey;
					if (confirmTimer) clearTimeout(confirmTimer);
					confirmTimer = setTimeout(
						() => clearPendingConfirm(),
						CONFIRM_TIMEOUT_MS,
					);
					state.badge = 'confirm-stop';
					state.lastAction = 'confirm-stop';
				}
				break;
			case 'confirm-stop-agent':
				if (
					state.pendingConfirmRoomKey &&
					state.pendingConfirmRoomKey === currentRoomKey
				) {
					const target = state.pendingConfirmRoomKey;
					clearPendingConfirm();
					host.stopAgent(target);
					state.lastAction = 'stop-agent';
				} else {
					clearPendingConfirm();
				}
				break;
			case 'cancel-stop-agent':
				clearPendingConfirm();
				state.lastAction = 'cancel';
				break;
			case 'insert-newline':
			case 'insert-paragraph':
				cancelAutoSend();
				appendToDraft(cmd.kind === 'insert-newline' ? '\n' : '\n\n', true);
				state.lastAction = cmd.kind;
				break;
			case 'cursor-start': {
				cancelAutoSend();
				const draft = host.getDraftText();
				if (draft) {
					voiceCaret = 0;
					caretDraft = draft;
				}
				state.lastAction = 'cursor-start';
				break;
			}
			case 'cursor-end':
				cancelAutoSend();
				resetVoiceCaret();
				state.lastAction = 'cursor-end';
				break;
			case 'insert-after-word': {
				cancelAutoSend();
				const cur = host.getDraftText();
				const edit = insertAfterWord(cur, cmd.word, prepareDictation(cmd.text));
				if (!edit) {
					state.error = `word-not-found:${cmd.word}`;
					break;
				}
				undoStack.push(cur);
				if (undoStack.length > 20) undoStack.shift();
				host.setDraftText(edit.text);
				voiceCaret = edit.caret;
				caretDraft = edit.text;
				state.lastAction = 'insert-after-word';
				break;
			}
			case 'reply-to-fragment':
				cancelAutoSend();
				if (host.replyToFragment?.(cmd.query)) {
					state.lastAction = 'reply-to-fragment';
				} else {
					state.error = `reply-not-found:${cmd.query}`;
				}
				break;
			case 'open-link':
			case 'open-path': {
				cancelAutoSend();
				const resolved = host.resolveOpenTarget?.(cmd) ?? {
					ok: false as const,
					error: 'open-unavailable',
				};
				if (!resolved.ok) {
					state.error = resolved.error;
					break;
				}
				const scope = cmd.kind === 'open-path' ? cmd.scope : null;
				schedulePendingAction('open-in-app', resolved.label, async () => {
					const ok =
						(await host?.runOpenTarget?.(resolved, cmd.app, scope)) ?? false;
					if (!ok) state.error = 'open-failed';
				});
				state.lastAction = cmd.kind;
				break;
			}
			case 'copy-message':
			case 'copy-code': {
				cancelAutoSend();
				const candidates = host.getCopyCandidates?.() ?? [];
				let text: string | null = null;
				if (cmd.kind === 'copy-message') {
					const picked = pickMessage(candidates, cmd.which);
					text = picked
						? cmd.plain
							? stripMarkdown(picked.body)
							: picked.body
						: null;
				} else {
					text = pickCodeBlock(candidates, cmd.which);
				}
				if (text === null) {
					state.error =
						cmd.kind === 'copy-code' ? 'no-code-block' : 'nothing-to-copy';
					break;
				}
				const ok = await host.copyToClipboard?.(text);
				if (ok) showNotice('copied');
				else state.error = 'copy-failed';
				state.lastAction = cmd.kind;
				break;
			}
			case 'promise-routine': {
				cancelAutoSend();
				const input = { title: cmd.title, date: cmd.date, time: cmd.time };
				schedulePendingAction(
					'create-routine',
					`${cmd.title} - ${cmd.date} ${cmd.time}`,
					async () => {
						const ok = (await host?.createRoutine?.(input)) ?? false;
						if (ok) showNotice('routineCreated');
						else state.error = 'routine-failed';
					},
				);
				pendingOnCancel = () => appendToDraft(cmd.original);
				state.lastAction = 'promise-routine';
				break;
			}
			case 'numbers-show': {
				cancelAutoSend();
				const count = host.showNumbers?.() ?? 0;
				state.numbersActive = count > 0;
				if (count === 0) state.error = 'nothing-numbered';
				state.lastAction = 'numbers-show';
				break;
			}
			case 'numbers-hide':
				cancelAutoSend();
				host.hideNumbers?.();
				state.numbersActive = false;
				state.lastAction = 'numbers-hide';
				break;
			case 'number-open':
			case 'number-reply':
			case 'number-copy': {
				cancelAutoSend();
				const action =
					cmd.kind === 'number-open'
						? 'open'
						: cmd.kind === 'number-reply'
							? 'reply'
							: 'copy';
				const result = (await host.numberAction?.(action, cmd.n)) ?? 'missing';
				if (result === 'ok') {
					if (action === 'copy') showNotice('copied');
					state.lastAction = cmd.kind;
					host.refreshNumbers?.();
				} else {
					state.error = `number-not-found:${cmd.n}`;
				}
				break;
			}
			case 'sleep':
				enterStandby();
				break;
			case 'walk-start':
				void walkOn();
				break;
			case 'dictate':
				if (!cmd.text) break;
				if (
					capturedRoomKey &&
					currentRoomKey &&
					capturedRoomKey !== currentRoomKey
				) {
					return;
				}
				if (
					!(await commitPolishedDictation(
						cmd.text,
						capturedRoomKey,
						fromPtt,
						capturedFocusGen,
					))
				) {
					return;
				}
				state.lastAction = 'dictate';
				if (state.active && sttSettings.settings.sendMode === 'auto') {
					startAutoSendCountdown();
				}
				break;
			case 'dictate-and-send':
				if (!cmd.text) break;
				if (
					capturedRoomKey &&
					currentRoomKey &&
					capturedRoomKey !== currentRoomKey
				) {
					return;
				}
				if (
					!(await commitPolishedDictation(
						cmd.text,
						capturedRoomKey,
						fromPtt,
						capturedFocusGen,
					))
				) {
					return;
				}
				state.lastAction = 'dictate-and-send';
				if (state.active) {
					schedulePendingAction('send', '', () => executeSend());
				} else {
					executeSend();
				}
				break;
		}
		if (state.badge !== 'sent' && state.badge !== 'confirm-stop') {
			refreshBadge();
		}
	};

	const WALK_TICK_MS = 1000;
	const WALK_HEARTBEAT_EVERY = 5;
	const WALK_SPEAK_MAX_MS = 90_000;
	const WALK_SUMMARY_MAX_CHARS = 4000;
	let walkDialog: WalkDialog | null = null;
	let walkTicker: ReturnType<typeof setInterval> | null = null;
	let walkIdleTimer: ReturnType<typeof setTimeout> | null = null;
	let walkStartedHandsFree = false;
	let walkSpeakSeq = 0;
	let walkUnlisten: Array<() => void> = [];
	let walkDeviceHandler: (() => void) | null = null;
	let walkStarting = false;
	let walkAttempt = 0;

	const subscribe = (
		name: string,
		handler: () => void,
		onReady: (unlisten: () => void) => void,
	): void => {
		try {
			void Promise.resolve(listen(name, handler))
				.then((un) => {
					if (typeof un === 'function') onReady(un);
				})
				.catch(() => undefined);
		} catch {
			return;
		}
	};

	const llmReady = (): boolean => {
		const llm = sttSettings.settings.llm;
		return llm.enabled && Boolean(llm.baseUrl.trim() || llm.builtinModel);
	};

	const letters = (s: string): string =>
		s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

	const squashText = (x: string): string => x.replace(/\s+/g, ' ').trim();
	const speakable = (x: string): string => squashText(speechString(x));

	const promptIsAudible = (plan: WalkPlan): boolean => {
		const prompt = confirmPrompt(plan);
		if (!prompt) return true;
		const needed =
			plan.action === 'send_message'
				? [plan.roomTitle, plan.text]
				: plan.action === 'create_routine'
					? [plan.title]
					: [];
		const heard = letters(speakable(prompt));
		return needed.every(
			(part) => letters(part) !== '' && heard.includes(letters(part)),
		);
	};

	const walkSpeak = (text: string): Promise<boolean> => {
		if (!state.walkActive) return Promise.resolve(false);
		const id = `walk-${++walkSpeakSeq}`;
		speaker.toggle(id, text);
		if (speaker.speakingId !== id) return Promise.resolve(false);
		return new Promise<boolean>((resolve) => {
			const startedAt = Date.now();
			const poll = setInterval(() => {
				const capped = Date.now() - startedAt > WALK_SPEAK_MAX_MS;
				if (speaker.speakingId !== id || capped) {
					clearInterval(poll);
					if (capped) speaker.stop();
					resolve(
						speaker.outcomeFor(id) === 'ended' &&
							state.walkActive &&
							speaker.speakingId !== id,
					);
				}
			}, 100);
		});
	};

	const resetWalkIdle = (): void => {
		if (walkIdleTimer) clearTimeout(walkIdleTimer);
		walkIdleTimer = setTimeout(
			() => walkOff('timeout'),
			talkV4.settings.walkIdleMinutes * 60_000,
		);
	};

	const buildWalkHost = (): WalkHost => ({
		rooms: () =>
			(host?.getRooms() ?? []).map((r) => ({ key: r.key, title: r.title })),
		plan: async (utterance, rooms, previous) => {
			const startedAt = Date.now();
			let raw: string;
			try {
				raw = await planWalkAction(
					utterance,
					rooms,
					previous ? JSON.stringify({ ...previous, id: undefined }) : null,
					sttSettings.settings.llm,
				);
			} catch (e) {
				const timedOut = e instanceof Error && e.message === 'timeout';
				recordLlm(
					'plan',
					{
						outcome: timedOut ? 'timeout' : 'error',
						ms: Date.now() - startedAt,
					},
					e instanceof Error ? e.message : '',
				);
				throw e;
			}
			recordLlm(
				'plan',
				{ outcome: 'ok', ms: Date.now() - startedAt },
				raw.slice(0, WALK_DETAIL_CHARS),
			);
			const plan = parseWalkPlan(raw, rooms, 0, speakable);
			if (plan && !promptIsAudible(plan)) return '{}';
			return raw;
		},
		listChats: async () => host?.walk?.listChats() ?? '',
		readThread: async (roomKey, summarize) => {
			const text = host?.walk?.threadText(roomKey) ?? '';
			if (!text) return 'No messages.';
			if (!summarize) return text;
			return summarizeForSpeech(
				text.slice(-WALK_SUMMARY_MAX_CHARS),
				sttSettings.settings.llm,
			);
		},
		sendMessage: async (roomKey, text) =>
			(await host?.walk?.sendToRoom(roomKey, text)) ?? false,
		createRoutine: async (input) =>
			(await host?.createRoutine?.(input)) ?? false,
		speak: walkSpeak,
		now: () => Date.now(),
		speakable,
	});

	const handleWalkUtterance = (text: string, startedAt: number): void => {
		if (!walkDialog) return;
		if (isWalkExitPhrase(text)) {
			walkOff('voice');
			return;
		}
		state.lastTranscript = text;
		void walkDialog.onUtterance(text, { startedAt });
	};

	const walkOff = (
		reason: 'voice' | 'timeout' | 'user' | 'system' | 'device' | 'stopped',
	): void => {
		walkAttempt += 1;
		if (!state.walkActive) return;
		const dialog = walkDialog;
		const stopHandsFree = walkStartedHandsFree;
		walkDialog = null;
		walkStartedHandsFree = false;
		state.walkActive = false;
		state.walkState = 'idle';
		if (walkTicker) clearInterval(walkTicker);
		walkTicker = null;
		if (walkIdleTimer) clearTimeout(walkIdleTimer);
		walkIdleTimer = null;
		walkUnlisten.forEach((fn) => fn());
		walkUnlisten = [];
		if (walkDeviceHandler) {
			navigator.mediaDevices?.removeEventListener?.(
				'devicechange',
				walkDeviceHandler,
			);
			walkDeviceHandler = null;
		}
		dialog?.stop();
		speaker.stop();
		standbyGen += 1;
		segmentQueue.length = 0;
		capture?.discardPending();
		void invoke('walk_mode_indicator', { active: false }).catch(
			() => undefined,
		);
		if (reason !== 'stopped') {
			playTalkCue('walk-off');
			state.lastAction = 'walk-off';
		}
		if (reason === 'voice' || reason === 'timeout' || reason === 'user') {
			const id = `walk-${++walkSpeakSeq}`;
			speaker.toggle(id, 'Walk mode off.');
		}
		if (stopHandsFree && reason !== 'stopped') stop();
		refreshBadge();
	};

	const checkWalkDevice = async (): Promise<void> => {
		const active = capture?.activeDeviceId();
		if (!state.walkActive || !active || active === 'default') return;
		const inputs = await enumerateAudioInputs();
		if (state.walkActive && !inputs.some((d) => d.deviceId === active)) {
			walkOff('device');
		}
	};

	const walkOn = async (): Promise<boolean> => {
		if (state.walkActive || walkStarting) return state.walkActive;
		if (!llmReady()) {
			showNotice('walkNeedsLlm');
			return false;
		}
		if (!speaker.available) {
			showNotice('walkNeedsVoice');
			return false;
		}
		walkStarting = true;
		const attempt = walkAttempt;
		const aborted = (): boolean => attempt !== walkAttempt || !state.active;
		try {
			const wasActive = state.active;
			if (!wasActive && !(await startHandsFree())) return false;
			if (aborted()) {
				if (!wasActive && state.active) stop();
				return false;
			}
			const wanted = sttSettings.settings.inputDeviceId?.trim();
			const actual = capture?.activeDeviceId() ?? null;
			if (wanted && actual && wanted !== actual) {
				if (!wasActive) stop();
				showNotice('walkDeviceMismatch');
				return false;
			}
			const unlisten: Array<() => void> = [];
			try {
				for (const name of ['walk://system-away', 'walk://force-off']) {
					unlisten.push(await listen(name, () => walkOff('system')));
				}
				await invoke('walk_mode_indicator', { active: true });
			} catch {
				unlisten.forEach((fn) => fn());
				if (!wasActive) stop();
				showNotice('walkIndicatorFailed');
				return false;
			}
			if (aborted()) {
				unlisten.forEach((fn) => fn());
				void invoke('walk_mode_indicator', { active: false }).catch(
					() => undefined,
				);
				if (!wasActive && state.active) stop();
				return false;
			}
			walkUnlisten = unlisten;
			walkStartedHandsFree = !wasActive;
			state.walkActive = true;
			state.standby = false;
			standbyGen += 1;
			segmentQueue.length = 0;
			capture?.discardPending();
			clearRescue();
			cancelAutoSend();
			clearPendingActionState(false);
			walkDialog = createWalkDialog(buildWalkHost(), (e) => {
				if (e.type === 'state') state.walkState = e.state;
				if (e.type === 'refused' && state.llmStatus) {
					state.llmStatus = {
						...state.llmStatus,
						detail: `refused (${e.reason}): ${e.raw.slice(
							0,
							WALK_DETAIL_CHARS,
						)}`,
					};
				}
				if (
					e.type === 'plan' ||
					e.type === 'executed' ||
					e.type === 'cancelled'
				) {
					resetWalkIdle();
				}
			});
			walkDialog.start();
			resetWalkIdle();
			let beat = 0;
			walkTicker = setInterval(() => {
				walkDialog?.tick();
				if (++beat % WALK_HEARTBEAT_EVERY === 0) {
					void Promise.resolve(invoke<boolean>('walk_mode_heartbeat'))
						.then((alive) => {
							if (alive === false) walkOff('system');
						})
						.catch(() => walkOff('system'));
				}
			}, WALK_TICK_MS);
			walkDeviceHandler = () => void checkWalkDevice();
			navigator.mediaDevices?.addEventListener?.(
				'devicechange',
				walkDeviceHandler,
			);
			if (!state.walkActive) return false;
			playTalkCue('walk-on');
			state.lastAction = 'walk-on';
			refreshBadge();
			return true;
		} finally {
			walkStarting = false;
		}
	};

	const onTrayWalkToggle = async (): Promise<void> => {
		let allowed = false;
		try {
			allowed = (await invoke<boolean>('walk_take_toggle')) === true;
		} catch {
			allowed = false;
		}
		if (state.walkActive) {
			walkOff('user');
			return;
		}
		if (walkStarting) {
			walkAttempt += 1;
			return;
		}
		if (allowed) await walkOn();
	};

	const toggleWalk = async (): Promise<boolean> => {
		if (walkStarting) {
			walkAttempt += 1;
			return false;
		}
		if (state.walkActive) {
			walkOff('user');
			return false;
		}
		return walkOn();
	};

	const handleTranscript = async (
		text: string,
		capturedRoomKey: string | null,
		fromPtt = false,
		capturedFocused = state.windowFocused,
		startedAt = Date.now(),
	): Promise<void> => {
		const trimmed = text.trim();
		if (!trimmed) return;
		if (state.walkActive && !fromPtt) {
			handleWalkUtterance(trimmed, startedAt);
			return;
		}
		const fGen = focusGen;
		if ((!state.windowFocused || !capturedFocused) && !fromPtt) {
			if (
				!state.windowFocused &&
				state.active &&
				sttSettings.settings.allowBackgroundFocus
			) {
				const focus = matchFocusPhrase(
					trimmed,
					parseCustomPhrases(sttSettings.settings.focusPhrases),
				);
				if (focus.matched) {
					void invoke('hotkey_open', { target: 'manager' }).catch(
						() => undefined,
					);
					playTalkCue('wake');
					state.lastAction = 'focus-window';
				}
			}
			return;
		}
		if (state.standby && !fromPtt) {
			const wake = matchWakePhrase(
				trimmed,
				parseCustomPhrases(sttSettings.settings.wakePhrases),
			);
			if (!wake.matched) {
				if (
					talkV4.settings.standbyRescue &&
					trimmed.split(/\s+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).length >=
						RESCUE_MIN_WORDS
				) {
					state.rescueText = trimmed;
					rescueRoomKey = capturedRoomKey;
				}
				return;
			}
			wakeFromStandby();
			if (!wake.remainder) {
				state.lastTranscript = '';
				return;
			}
			state.lastTranscript = trimmed;
			const rooms = host?.getRooms() ?? [];
			let cmd = routeVoiceInput(wake.remainder, {
				rooms,
				pendingConfirmation: null,
				autoScrollActive: host?.isAutoScrolling?.() ?? false,
				techNormalize: sttSettings.settings.techNormalize,
				numbersActive: state.numbersActive,
				customSleepPhrases: parseCustomPhrases(
					sttSettings.settings.sleepPhrases,
				),
				customSendPhrases: parseCustomPhrases(sttSettings.settings.sendPhrases),
			});
			if (
				sttSettings.settings.llm.enabled &&
				sttSettings.settings.llm.resolveCommands &&
				(cmd.kind === 'room-not-found' ||
					(cmd.kind === 'dictate' && looksShortOrCommandLike(cmd.text)))
			) {
				const gen = sessionGen;
				const rGen = roomGen;
				const sGen = standbyGen;
				const result = await resolveAmbiguousCommandDetailed(
					wake.remainder,
					rooms,
					sttSettings.settings.llm,
				);
				recordLlm('resolve', result);
				const resolved = result.command;
				if (
					gen !== sessionGen ||
					rGen !== roomGen ||
					sGen !== standbyGen ||
					(!fromPtt && (fGen !== focusGen || !state.windowFocused))
				) {
					return;
				}
				if (resolved) cmd = resolved;
			}
			await executeCommand(cmd, capturedRoomKey, fromPtt, fGen);
			return;
		}
		state.lastTranscript = trimmed;
		const rooms = host?.getRooms() ?? [];
		let cmd = routeVoiceInput(trimmed, {
			rooms,
			pendingConfirmation: state.pendingConfirmRoomKey ? 'stop-agent' : null,
			pendingAction: state.pendingActionKind !== null,
			autoScrollActive: host?.isAutoScrolling?.() ?? false,
			techNormalize: sttSettings.settings.techNormalize,
			numbersActive: state.numbersActive,
			customSleepPhrases: parseCustomPhrases(sttSettings.settings.sleepPhrases),
			customSendPhrases: parseCustomPhrases(sttSettings.settings.sendPhrases),
		});
		if (
			sttSettings.settings.llm.enabled &&
			sttSettings.settings.llm.resolveCommands &&
			(cmd.kind === 'room-not-found' ||
				(cmd.kind === 'dictate' && looksShortOrCommandLike(cmd.text)))
		) {
			const gen = sessionGen;
			const rGen = roomGen;
			const sGen = standbyGen;
			const result = await resolveAmbiguousCommandDetailed(
				trimmed,
				rooms,
				sttSettings.settings.llm,
			);
			recordLlm('resolve', result);
			const resolved = result.command;
			if (
				gen !== sessionGen ||
				rGen !== roomGen ||
				sGen !== standbyGen ||
				(!fromPtt && (fGen !== focusGen || !state.windowFocused))
			) {
				return;
			}
			if (resolved) cmd = resolved;
		}
		await executeCommand(cmd, capturedRoomKey, fromPtt, fGen);
	};

	const enqueueSegment = (segment: CaptureSegment): void => {
		const allowBgFocus =
			state.active && sttSettings.settings.allowBackgroundFocus;
		if (
			!state.windowFocused &&
			!state.pttActive &&
			!allowBgFocus &&
			!state.walkActive
		) {
			capture?.discardPending();
			return;
		}
		if (
			state.standby &&
			state.windowFocused &&
			!state.pttActive &&
			talkV4.settings.standbyThud &&
			segment.durationMs >= THUD_MIN_MS &&
			Date.now() - lastThudAt >= THUD_COOLDOWN_MS
		) {
			lastThudAt = Date.now();
			playTalkCue('thud');
		}
		if (segmentQueue.length >= (polishRunning + polishWaiting > 0 ? 8 : 4)) {
			segmentQueue.shift();
		}
		segmentQueue.push({
			segment,
			gen: sessionGen,
			roomGen,
			standbyGen,
			capturedRoomKey: host?.getActiveRoomKey() ?? null,
			fromPtt: state.pttActive,
			capturedFocused: state.windowFocused,
			startedAt: Date.now() - segment.durationMs,
		});
		void drainSegmentQueue();
	};

	const drainSegmentQueue = async (): Promise<void> => {
		if (drainingQueue) return;
		drainingQueue = true;
		try {
			while (segmentQueue.length > 0) {
				const item = segmentQueue.shift()!;
				if (
					item.gen !== sessionGen ||
					item.roomGen !== roomGen ||
					item.standbyGen !== standbyGen
				) {
					continue;
				}
				state.transcribing = true;
				state.error = null;
				refreshBadge();
				try {
					const res = await invoke<TranscribeResponse>(
						'manager_stt_transcribe',
						{
							audioPcmB64: item.segment.pcm16Base64,
							sampleRate: item.segment.sampleRate,
							language: sttSettings.settings.language,
							prompt: buildWhisperPrompt(
								host?.getRooms() ?? [],
								sttSettings.settings,
							),
						},
					);
					if (
						item.gen !== sessionGen ||
						item.roomGen !== roomGen ||
						item.standbyGen !== standbyGen
					) {
						continue;
					}
					await handleTranscript(
						res.text,
						item.capturedRoomKey,
						item.fromPtt,
						item.capturedFocused,
						item.startedAt,
					);
				} catch (e) {
					if (item.gen !== sessionGen) continue;
					state.error = String(e);
				}
			}
		} finally {
			drainingQueue = false;
			state.transcribing = false;
			if (state.badge !== 'sent' && state.badge !== 'confirm-stop') {
				refreshBadge();
			}
		}
	};

	const ensureCapture = async (pttOnly: boolean): Promise<void> => {
		if (capture) {
			capture.setPttMode(pttOnly);
			syncCapturePause();
			return;
		}
		const gen = sessionGen;
		const instance = new SttAudioCapture({
			onLevel: (level, speaking) => {
				if (gen !== sessionGen || capture !== instance) return;
				state.level = level;
				state.speaking = speaking;
				state.bars = [...state.bars.slice(1), level];
				if (speaking && autoSendSnapshot) {
					cancelAutoSend();
				}
				if (state.badge !== 'sent' && state.badge !== 'confirm-stop') {
					refreshBadge();
				}
			},
			onSegment: (seg) => {
				if (gen !== sessionGen || capture !== instance) return;
				enqueueSegment(seg);
			},
			onBargeIn: () => {
				if (gen !== sessionGen || capture !== instance) return;
				instance.setBargeInMonitor(null);
				if (!state.windowFocused || !state.pausedByTts || state.muted) {
					instance.discardPending();
					return;
				}
				clearTtsCooldown();
				state.pausedByTts = false;
				syncCapturePause();
				speaker.stop();
				state.lastAction = 'barge-in';
			},
			onError: (reason) => {
				if (gen !== sessionGen || capture !== instance) return;
				walkOff('device');
				stop();
				state.error = reason;
			},
		});
		capture = instance;
		instance.setVadPreset(vadPreset());
		try {
			await instance.start(pttOnly, sttSettings.settings.inputDeviceId);
			if (gen !== sessionGen || capture !== instance) {
				instance.stop();
				if (capture === instance) capture = null;
				return;
			}
			syncCapturePause();
		} catch (e) {
			instance.stop();
			if (capture === instance) capture = null;
			throw e;
		}
	};

	const startHandsFree = async (): Promise<boolean> => {
		if (state.active) return true;
		state.error = null;
		if (!sttSettings.loaded) await sttSettings.load();
		if (sttSettings.settings.engine === 'local') {
			if (!sttModels.loaded) await sttModels.refresh();
			if (!sttModels.isReady(sttSettings.settings.localModel)) {
				state.error = 'model-not-installed';
				return false;
			}
		}
		sessionGen += 1;
		const gen = sessionGen;
		state.active = true;
		state.muted = false;
		state.standby = false;
		state.pausedByTts = speaker.speakingId !== null;
		try {
			await ensureCapture(false);
			if (gen !== sessionGen) return false;
			refreshBadge();
			return true;
		} catch (e) {
			if (gen !== sessionGen) return false;
			state.active = false;
			state.error = String(e);
			refreshBadge();
			return false;
		}
	};

	const stop = (): void => {
		sessionGen += 1;
		walkOff('stopped');
		host?.hideNumbers?.();
		state.numbersActive = false;
		if (noticeTimer) clearTimeout(noticeTimer);
		noticeTimer = null;
		state.notice = '';
		state.llmStatus = null;
		polishUndo = null;
		roomGen += 1;
		standbyGen += 1;
		pttPressToken += 1;
		pttHeld = false;
		segmentQueue = [];
		clearTtsCooldown();
		clearSentBadgeTimer();
		cancelAutoSend();
		clearPendingActionState(false);
		clearPendingConfirm();
		host?.stopAutoScroll?.();
		capture?.stop();
		capture = null;
		state.active = false;
		state.pttActive = false;
		state.muted = false;
		state.standby = false;
		state.pausedByTts = false;
		state.speaking = false;
		state.transcribing = false;
		state.level = 0;
		state.bars = Array<number>(BAR_COUNT).fill(0);
		state.helpOpen = false;
		state.badge = 'idle';
		state.error = null;
		clearRescue();
	};

	const toggleHandsFree = async (): Promise<boolean> => {
		if (state.active || state.error) {
			stop();
			return false;
		}
		return startHandsFree();
	};

	const toggleMute = (): void => {
		if (!state.active || state.standby) return;
		state.muted = !state.muted;
		if (state.muted) {
			capture?.setBargeInMonitor(null);
			cancelAutoSend();
			clearPendingActionState(false);
		}
		syncCapturePause();
	};

	const startPtt = async (): Promise<void> => {
		if (pttHeld || state.pttActive) return;
		pttHeld = true;
		const pressToken = ++pttPressToken;
		state.error = null;
		capture?.setBargeInMonitor(null);
		if (speaker.speakingId !== null) {
			speaker.stop();
		}
		state.pausedByTts = false;
		clearTtsCooldown();
		cancelAutoSend();
		clearPendingActionState(false);
		if (!sttSettings.loaded) await sttSettings.load();
		if (!pttHeld || pressToken !== pttPressToken) return;
		if (sttSettings.settings.engine === 'local') {
			if (!sttModels.loaded) await sttModels.refresh();
			if (!pttHeld || pressToken !== pttPressToken) return;
			if (!sttModels.isReady(sttSettings.settings.localModel)) {
				pttHeld = false;
				state.error = 'model-not-installed';
				return;
			}
		}
		if (!state.active) {
			sessionGen += 1;
		}
		state.pttActive = true;
		try {
			await ensureCapture(true);
			if (!pttHeld || pressToken !== pttPressToken) {
				endPtt();
				return;
			}
			refreshBadge();
		} catch (e) {
			pttHeld = false;
			state.pttActive = false;
			state.error = String(e);
			refreshBadge();
		}
	};

	const endPtt = (): void => {
		pttHeld = false;
		pttPressToken += 1;
		if (!state.pttActive) return;
		state.pttActive = false;
		if (state.active) {
			capture?.setPttMode(false);
			syncCapturePause();
		} else {
			capture?.flushPtt();
			capture?.stop();
			capture = null;
			refreshBadge();
		}
	};

	const confirmStopAgent = (): void => {
		if (!state.pendingConfirmRoomKey || !host) return;
		const target = state.pendingConfirmRoomKey;
		clearPendingConfirm();
		host.stopAgent(target);
		state.lastAction = 'stop-agent';
	};

	const onRoomChanged = (): void => {
		roomGen += 1;
		segmentQueue = [];
		cancelAutoSend();
		clearPendingActionState(false);
		clearPendingConfirm();
		host?.stopAutoScroll?.();
		undoStack = [];
		clearRescue();
		host?.hideNumbers?.();
		state.numbersActive = false;
	};

	const onUserTyped = (): void => {
		if (autoSendSnapshot) cancelAutoSend();
		if (pendingActionDraftGuard) clearPendingActionState(false);
	};

	const rescueWake = async (): Promise<void> => {
		const text = state.rescueText;
		const roomKey = rescueRoomKey;
		clearRescue();
		if (!text || !state.standby) return;
		wakeFromStandby();
		await handleTranscript(text, roomKey);
	};

	let walkToggleBound = false;
	const bindHost = (nextHost: TalkActionHost | null): void => {
		host = nextHost;
		if (nextHost && !walkToggleBound) {
			walkToggleBound = true;
			subscribe(
				'walk://toggle',
				() => void onTrayWalkToggle(),
				() => undefined,
			);
		}
	};

	const sendDraftNow = (): void => {
		cancelAutoSend();
		executeSend();
	};

	const clearDraftNow = (): void => {
		cancelAutoSend();
		if (host?.getDraftText()) {
			undoStack.push(host.getDraftText());
			if (undoStack.length > 20) undoStack.shift();
		}
		host?.setDraftText('');
	};

	return {
		state,
		bindHost,
		startHandsFree,
		stop,
		toggleHandsFree,
		toggleMute,
		toggleWalk,
		enterStandby,
		wakeFromStandby,
		startPtt,
		endPtt,
		cancelAutoSend,
		cancelPendingAction,
		executePendingActionNow,
		sendDraftNow,
		clearDraftNow,
		confirmStopAgent,
		cancelStopAgent: clearPendingConfirm,
		onRoomChanged,
		onUserTyped,
		rescueWake,
		rescueIgnore: clearRescue,
		getRooms: (): RoomMatchCandidate[] => host?.getRooms() ?? [],
		setWindowFocused: (focused: boolean) => {
			if (state.windowFocused === focused) return;
			state.windowFocused = focused;
			focusGen += 1;
			if (!state.pttActive) {
				standbyGen += 1;
				segmentQueue.length = 0;
				capture?.discardPending();
			}
			if (!focused) capture?.setBargeInMonitor(null);
			if (!focused && !state.pttActive) {
				cancelAutoSend();
				clearPendingActionState(false);
				host?.stopAutoScroll?.();
			}
			refreshBadge();
		},
		processTranscriptForTest: async (
			text: string,
			capturedRoomKey: string | null = null,
			capturedFocused = state.windowFocused,
		) => {
			await handleTranscript(text, capturedRoomKey, false, capturedFocused);
		},
	};
};

export const trimLastSentence = (text: string): string => {
	const trimmed = text.trimEnd();
	if (!trimmed) return '';
	let lastIdx = -1;
	for (const m of trimmed.matchAll(/(?<=[.!?…])\s+/gu)) {
		if (typeof m.index === 'number') lastIdx = m.index;
	}
	if (lastIdx === -1) return '';
	return trimmed.slice(0, lastIdx).trimEnd();
};

export const trimLastParagraph = (text: string): string => {
	const trimmed = text.trimEnd();
	if (!trimmed) return '';
	const idx = trimmed.lastIndexOf('\n');
	if (idx === -1) return '';
	return trimmed.slice(0, idx).trimEnd();
};

export const buildWhisperPrompt = (
	rooms: RoomMatchCandidate[],
	settings: SttSettings,
): string => {
	const tokens: string[] = [];
	for (const r of rooms.slice(0, 12)) {
		if (r.title?.trim()) tokens.push(r.title.trim());
	}
	for (const p of parseCustomPhrases(settings.sendPhrases)) {
		tokens.push(p);
	}
	for (const p of parseCustomPhrases(settings.wakePhrases)) {
		tokens.push(p);
	}
	const unique = [...new Set(tokens)];
	let out = '';
	for (const t of unique) {
		const next = out ? `${out}, ${t}` : t;
		if (next.length > 200) break;
		out = next;
	}
	return out;
};

export const talkMode = createTalkModeController();
