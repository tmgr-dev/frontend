import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { reactive, watch } from 'vue';
import { speaker } from '../tts/speaker';
import { SttAudioCapture, type CaptureSegment } from './audioCapture';
import {
	matchWakePhrase,
	parseCustomPhrases,
	routeVoiceInput,
	type RoomMatchCandidate,
	type VoiceCommand,
} from './commandRouter';
import { playTalkCue } from './talkCue';
import {
	defaultVoiceLlmSettings,
	looksShortOrCommandLike,
	polishDictatedText,
	resolveAmbiguousCommand,
	type VoiceLlmSettings,
} from './voiceLlm';

export type SttEngineKind = 'local' | 'cloud';
export type SttModelId = 'tiny' | 'base' | 'small' | 'medium' | 'turbo';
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
	cloud: CloudSttSettings;
	llm: VoiceLlmSettings;
}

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
	expandLast: () => void;
	closeModal: () => void;
	nextChat: (step: 1 | -1) => void;
	nextUnread: () => void;
	nextQuestions: () => void;
	readAloud: () => void;
	showQuestions: () => void;
	dropAllQuestions: () => void;
	openArtifacts: () => void;
	stopAgent: (roomKey: string) => void;
}

const PROGRESS_EVENT = 'manager://stt-progress';
const CANCELLED = /cancel/i;
const TTS_COOLDOWN_MS = 450;
export const AUTO_SEND_MS = 1800;
const AUTO_SEND_TICK_MS = 60;
const CONFIRM_TIMEOUT_MS = 10_000;
const SENT_BADGE_MS = 1600;
const BAR_COUNT = 12;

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

const createTalkModeController = () => {
	let capture: SttAudioCapture | null = null;
	let host: TalkActionHost | null = null;
	let sessionGen = 0;
	let roomGen = 0;
	let standbyGen = 0;
	let pttPressToken = 0;
	let pttHeld = false;
	let segmentQueue: Array<{
		segment: CaptureSegment;
		gen: number;
		roomGen: number;
		standbyGen: number;
		capturedRoomKey: string | null;
		fromPtt: boolean;
	}> = [];
	let drainingQueue = false;
	let ttsCooldownTimer: ReturnType<typeof setTimeout> | null = null;
	let autoSendTimer: ReturnType<typeof setInterval> | null = null;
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
		pendingConfirmRoomKey: null as string | null,
		helpOpen: false,
	});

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
				speaker.stop();
				return;
			}
			state.pausedByTts = true;
			cancelAutoSend();
			syncCapturePause();
			return;
		}
		if (!state.pausedByTts) return;
		const gen = sessionGen;
		ttsCooldownTimer = setTimeout(() => {
			ttsCooldownTimer = null;
			if (gen !== sessionGen || speaker.speakingId !== null) return;
			state.pausedByTts = false;
			syncCapturePause();
		}, TTS_COOLDOWN_MS);
	};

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
		const gen = sessionGen;
		const endsAt = Date.now() + AUTO_SEND_MS;
		autoSendSnapshot = { roomKey, draftText, gen, endsAt };
		state.autoSendRemainingMs = AUTO_SEND_MS;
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
			state.autoSendProgress = left / AUTO_SEND_MS;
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
		void host.sendDraft();
		state.badge = 'sent';
		clearSentBadgeTimer();
		sentBadgeTimer = setTimeout(() => {
			sentBadgeTimer = null;
			refreshBadge();
		}, SENT_BADGE_MS);
	};

	const appendToDraft = (text: string): void => {
		if (!host || !text.trim()) return;
		const prev = host.getDraftText();
		undoStack.push(prev);
		if (undoStack.length > 20) undoStack.shift();
		const sep =
			prev === '' || prev.endsWith(' ') || prev.endsWith('\n') ? '' : ' ';
		host.setDraftText(prev + sep + text.trim());
	};

	const enterStandby = (): void => {
		if (!state.active || state.standby) return;
		standbyGen += 1;
		segmentQueue = [];
		capture?.discardPending();
		cancelAutoSend();
		clearPendingConfirm();
		clearSentBadgeTimer();
		state.muted = false;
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
		state.lastAction = 'wake';
		if (!state.muted) playTalkCue('wake');
		syncCapturePause();
	};

	const executeCommand = async (
		cmd: VoiceCommand,
		capturedRoomKey: string | null,
	): Promise<void> => {
		if (!host) return;
		const currentRoomKey = host.getActiveRoomKey();
		if (capturedRoomKey !== currentRoomKey) {
			return;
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
				await host.selectRoom(cmd.roomKey);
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
				if (host.getDraftText()) {
					undoStack.push(host.getDraftText());
					if (undoStack.length > 20) undoStack.shift();
				}
				host.setDraftText('');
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
					undoStack.push(draft);
					if (undoStack.length > 20) undoStack.shift();
					host.setDraftText(trimLastParagraph(draft));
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
					const polished = await polishDictatedText(
						draft,
						sttSettings.settings.llm,
					);
					if (
						gen !== sessionGen ||
						rGen !== roomGen ||
						sGen !== standbyGen ||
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
				if (undoStack.length > 0) {
					host.setDraftText(undoStack.pop() ?? '');
				}
				state.lastAction = 'undo-last';
				break;
			case 'cancel': {
				const hadCountdown = autoSendSnapshot !== null;
				const hadConfirm = state.pendingConfirmRoomKey !== null;
				cancelAutoSend();
				clearPendingConfirm();
				if (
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
				host.openArtifacts();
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
			case 'sleep':
				enterStandby();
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
				appendToDraft(cmd.text);
				state.lastAction = 'dictate';
				if (state.active && sttSettings.settings.sendMode === 'auto') {
					startAutoSendCountdown();
				}
				break;
		}
		if (state.badge !== 'sent' && state.badge !== 'confirm-stop') {
			refreshBadge();
		}
	};

	const handleTranscript = async (
		text: string,
		capturedRoomKey: string | null,
		fromPtt = false,
	): Promise<void> => {
		const trimmed = text.trim();
		if (!trimmed) return;
		if (!state.windowFocused && !fromPtt) return;
		if (state.standby && !fromPtt) {
			const wake = matchWakePhrase(
				trimmed,
				parseCustomPhrases(sttSettings.settings.wakePhrases),
			);
			if (!wake.matched) return;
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
				techNormalize: sttSettings.settings.techNormalize,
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
				const resolved = await resolveAmbiguousCommand(
					wake.remainder,
					rooms,
					sttSettings.settings.llm,
				);
				if (
					gen !== sessionGen ||
					rGen !== roomGen ||
					sGen !== standbyGen ||
					(!state.windowFocused && !fromPtt)
				) {
					return;
				}
				if (resolved) cmd = resolved;
			}
			await executeCommand(cmd, capturedRoomKey);
			return;
		}
		state.lastTranscript = trimmed;
		const rooms = host?.getRooms() ?? [];
		let cmd = routeVoiceInput(trimmed, {
			rooms,
			pendingConfirmation: state.pendingConfirmRoomKey ? 'stop-agent' : null,
			techNormalize: sttSettings.settings.techNormalize,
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
			const resolved = await resolveAmbiguousCommand(
				trimmed,
				rooms,
				sttSettings.settings.llm,
			);
			if (
				gen !== sessionGen ||
				rGen !== roomGen ||
				sGen !== standbyGen ||
				(!state.windowFocused && !fromPtt)
			) {
				return;
			}
			if (resolved) cmd = resolved;
		}
		await executeCommand(cmd, capturedRoomKey);
	};

	const enqueueSegment = (segment: CaptureSegment): void => {
		if (!state.windowFocused && !state.pttActive) {
			capture?.discardPending();
			return;
		}
		if (segmentQueue.length >= 4) {
			segmentQueue.shift();
		}
		segmentQueue.push({
			segment,
			gen: sessionGen,
			roomGen,
			standbyGen,
			capturedRoomKey: host?.getActiveRoomKey() ?? null,
			fromPtt: state.pttActive,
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
					await handleTranscript(res.text, item.capturedRoomKey, item.fromPtt);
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
			onError: (reason) => {
				if (gen !== sessionGen || capture !== instance) return;
				stop();
				state.error = reason;
			},
		});
		capture = instance;
		try {
			await instance.start(pttOnly);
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
		roomGen += 1;
		standbyGen += 1;
		pttPressToken += 1;
		pttHeld = false;
		segmentQueue = [];
		clearTtsCooldown();
		clearSentBadgeTimer();
		cancelAutoSend();
		clearPendingConfirm();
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
		if (state.muted) cancelAutoSend();
		syncCapturePause();
	};

	const startPtt = async (): Promise<void> => {
		if (pttHeld || state.pttActive) return;
		pttHeld = true;
		const pressToken = ++pttPressToken;
		state.error = null;
		if (speaker.speakingId !== null) {
			speaker.stop();
		}
		state.pausedByTts = false;
		clearTtsCooldown();
		cancelAutoSend();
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
		clearPendingConfirm();
		undoStack = [];
	};

	const onUserTyped = (): void => {
		if (autoSendSnapshot) cancelAutoSend();
	};

	const bindHost = (nextHost: TalkActionHost | null): void => {
		host = nextHost;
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
		enterStandby,
		wakeFromStandby,
		startPtt,
		endPtt,
		cancelAutoSend,
		sendDraftNow,
		clearDraftNow,
		confirmStopAgent,
		cancelStopAgent: clearPendingConfirm,
		onRoomChanged,
		onUserTyped,
		setWindowFocused: (focused: boolean) => {
			if (state.windowFocused === focused) return;
			state.windowFocused = focused;
			if (!focused && !state.pttActive) {
				standbyGen += 1;
				segmentQueue.length = 0;
				capture?.discardPending();
				cancelAutoSend();
			}
			refreshBadge();
		},
		processTranscriptForTest: async (
			text: string,
			capturedRoomKey: string | null = null,
		) => {
			await handleTranscript(text, capturedRoomKey, false);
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
