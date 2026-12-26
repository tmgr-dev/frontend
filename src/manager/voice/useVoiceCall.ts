import { reactive, ref, watch, type Ref } from 'vue';
import {
	roomKey,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
} from '../types';
import { VoiceAudioEngine } from './audioEngine';
import {
	createTauriScreenAssistBridge,
	type ScreenAssistBridge,
} from './screenAssistBridge';
import {
	buildFallbackCallSummary,
	detectSessionTransitions,
	executeVoiceTool,
	formatCallSummaryMarkdown,
	formatChatMessageForVoiceContext,
	formatLiveActionNote,
	LIVE_ACTION_TOOLS,
	snapshotSessions,
	VOICE_CONTEXT_MESSAGE_MAX_CHARS,
	type SessionSnapshot,
	type ToolExecutionResult,
	type VoiceToolBridgeDeps,
} from './toolBridge';
import type {
	AudioDeviceOption,
	ScreenFrameTrigger,
	ScreenShareMode,
	ServerWireMessage,
	VoiceActionCard,
	VoiceAgentState,
	VoiceCallPhase,
	VoiceCallSummary,
	VoiceConfirmRequest,
	VoiceContextUpdateMessage,
	VoiceTranscriptItem,
} from './types';
import {
	VoiceCallClient,
	type VoiceCallStartParams,
	type VoiceCallTransport,
} from './voiceCallClient';
import { createWebRtcVoiceTransport } from './webrtcTransport';

export interface VoiceCallState {
	phase: VoiceCallPhase;
	agentState: VoiceAgentState;
	callId: string;
	provider: string;
	muted: boolean;
	inputLevel: number;
	durationSec: number;
	error: string;
	transcript: VoiceTranscriptItem[];
	actions: VoiceActionCard[];
	pendingConfirm: VoiceConfirmRequest | null;
	inputDevices: AudioDeviceOption[];
	outputDevices: AudioDeviceOption[];
	selectedInputId: string;
	selectedOutputId: string;
	screenShareMode: ScreenShareMode;
	screenRevision: number;
	screenError: string;
}

export interface UseVoiceCallOptions {
	apiBase?: string;
	createTransport?: () => VoiceCallTransport;
	audioEngine?: VoiceAudioEngine;
	screenAssist?: ScreenAssistBridge;
	toolDeps?: VoiceToolBridgeDeps;
	onSummary?: (
		summary: VoiceCallSummary,
		markdown: string,
		originRoom: RoomRef | null,
	) => void;
	onPostNote?: (note: {
		id: string;
		markdown: string;
		originRoom: RoomRef | null;
	}) => void;
	roomsRef?: Ref<RoomInfo[]>;
	getRooms?: () => RoomInfo[];
	getRoomMessages?: (room: RoomRef) => ChatMessage[];
}

export function createVoiceCallController(options: UseVoiceCallOptions = {}) {
	const state = reactive<VoiceCallState>({
		phase: 'idle',
		agentState: 'listening',
		callId: '',
		provider: '',
		muted: false,
		inputLevel: 0,
		durationSec: 0,
		error: '',
		transcript: [],
		actions: [],
		pendingConfirm: null,
		inputDevices: [],
		outputDevices: [],
		selectedInputId: '',
		selectedOutputId: '',
		screenShareMode: 'off',
		screenRevision: 0,
		screenError: '',
	});

	const screenAssist: ScreenAssistBridge =
		options.screenAssist ?? createTauriScreenAssistBridge();
	let unlistenScreenKilled: (() => void) | null = null;
	let inFlightScreenCapture: Promise<boolean> | null = null;
	let queuedScreenTrigger: ScreenFrameTrigger | null = null;
	let lastKilledRevision = 0;
	let screenActionQueue: Promise<unknown> = Promise.resolve();
	const MAX_CAPTURE_ITERATIONS = 4;

	let durationTimer: ReturnType<typeof setInterval> | null = null;
	let startedAtMs = 0;
	let lastSessionSnapshot = new Map<string, SessionSnapshot>();
	const emittedEvents = new Set<string>();
	const seenContextFingerprints = new Map<string, string>();
	const seenContextFallbackKeys = new Set<string>();
	const baselineMessageIds = new Set<string>();
	let baselineTailId: string | null = null;
	const postedLiveActions = new Set<string>();
	const pendingClientActionRefs = new Map<string, number>();
	const pendingServerActionRefs = new Map<string, number>();
	const toolResultCache = new Map<string, Promise<ToolExecutionResult>>();
	const approvedConfirmations = new Map<string, number>();
	const pendingConfirmQueue: VoiceConfirmRequest[] = [];
	const delegatedSessionIds = new Set<string>();
	const postedSummaryCallIds = new Set<string>();
	let summaryHandled = false;
	let callGen = 0;
	let endingCallGen = 0;
	let endingPromise: Promise<void> | null = null;
	let inFlightAudioStart: Promise<void> | null = null;
	const originRoomRef = ref<RoomRef | null>(null);
	const MAX_CONTEXT_BATCH_MESSAGES = 10;
	const MAX_CONTEXT_BATCH_CHARS = 2400;
	const MAX_CONTEXT_UPDATES_PER_CALL = 60;
	const MAX_CONTEXT_CHARS_PER_CALL = 24_000;
	const MAX_POSTED_SUMMARY_IDS = 100;
	let contextUpdatesSent = 0;
	let contextCharsSent = 0;

	const recordPostedSummaryCallId = (id: string) => {
		if (!id) return;
		postedSummaryCallIds.add(id);
		if (postedSummaryCallIds.size > MAX_POSTED_SUMMARY_IDS) {
			const oldest = postedSummaryCallIds.values().next().value;
			if (oldest) postedSummaryCallIds.delete(oldest);
		}
	};

	const emitCallSummaryOnce = (
		serverSummary: VoiceCallSummary | null,
		targetGen: number,
		targetRoom: RoomRef | null,
	) => {
		if (!isTransportGenActive(targetGen)) {
			return;
		}
		const effectiveCallId = serverSummary?.call_id || state.callId || '';
		if (
			summaryHandled ||
			(effectiveCallId && postedSummaryCallIds.has(effectiveCallId))
		) {
			return;
		}

		const localTurns = state.transcript
			.map((t) => ({
				item_id: t.item_id,
				role: t.role,
				text: t.text.trim(),
			}))
			.filter((t) => t.text.length > 0);

		let finalSummary: VoiceCallSummary | null = null;
		if (serverSummary) {
			const serverTurns = (serverSummary.transcript ?? [])
				.map((t) => ({
					...(t.item_id ? { item_id: t.item_id } : {}),
					role: t.role,
					text: (t.text ?? '').trim(),
				}))
				.filter((t) => t.text.length > 0);

			const mergedTurns: Array<{
				role: string;
				text: string;
				item_id?: string;
			}> = localTurns.map((t) => ({
				role: t.role,
				text: t.text,
				item_id: t.item_id,
			}));
			const indexByItemId = new Map<string, number>();
			mergedTurns.forEach((t, idx) => {
				if (t.item_id) indexByItemId.set(t.item_id, idx);
			});
			for (const st of serverTurns) {
				if (st.item_id && indexByItemId.has(st.item_id)) {
					const idx = indexByItemId.get(st.item_id)!;
					if (st.text.length >= mergedTurns[idx].text.length) {
						mergedTurns[idx] = { ...mergedTurns[idx], text: st.text };
					}
					continue;
				}
				const alreadyPresent = mergedTurns.some(
					(mt) => mt.role === st.role && mt.text === st.text,
				);
				if (!alreadyPresent) {
					if (st.item_id) indexByItemId.set(st.item_id, mergedTurns.length);
					mergedTurns.push(st);
				}
			}

			const mergedActions =
				serverSummary.actions && serverSummary.actions.length > 0
					? serverSummary.actions
					: [...state.actions];

			if (mergedTurns.length === 0) {
				summaryHandled = true;
				return;
			}

			const enrichedFromLocal = mergedTurns.length > serverTurns.length;
			finalSummary = {
				...serverSummary,
				call_id: effectiveCallId || 'call',
				duration_sec: Math.max(
					serverSummary.duration_sec ?? 0,
					state.durationSec,
				),
				transcript: mergedTurns,
				actions: mergedActions,
				summary_md: enrichedFromLocal ? '' : serverSummary.summary_md,
			};
		} else {
			finalSummary = buildFallbackCallSummary({
				callId: effectiveCallId || `call_${targetGen}`,
				durationSec: state.durationSec,
				transcript: state.transcript,
				actions: state.actions,
			});
			if (!finalSummary) {
				summaryHandled = true;
				return;
			}
		}

		summaryHandled = true;
		recordPostedSummaryCallId(finalSummary.call_id);
		const md = formatCallSummaryMarkdown(finalSummary);
		options.onSummary?.(finalSummary, md, targetRoom);
	};

	const consumeRefCounter = (
		map: Map<string, number>,
		key: string,
	): boolean => {
		const count = map.get(key) ?? 0;
		if (count <= 0) return false;
		if (count === 1) map.delete(key);
		else map.set(key, count - 1);
		return true;
	};

	const incrementRefCounter = (map: Map<string, number>, key: string): void => {
		map.set(key, (map.get(key) ?? 0) + 1);
	};

	const emitLiveNote = (id: string, markdown: string) => {
		options.onPostNote?.({
			id,
			markdown,
			originRoom: originRoomRef.value,
		});
	};

	const postClientToolLiveAction = (
		toolCallId: string,
		name: string,
		args: Record<string, unknown>,
		data: unknown,
	) => {
		if (name !== 'spawn_session' && name !== 'send_to_session') return;
		const dedupeKey = `tool:${toolCallId}`;
		const rec = (data && typeof data === 'object' ? data : {}) as Record<
			string,
			unknown
		>;
		const sessionId =
			typeof rec.session_id === 'string' && rec.session_id.trim()
				? rec.session_id.trim()
				: typeof args.session_id === 'string' && args.session_id.trim()
					? args.session_id.trim()
					: '';
		const refKey = sessionId ? `ref:${name}:${sessionId}` : '';
		if (postedLiveActions.has(dedupeKey)) {
			return;
		}
		postedLiveActions.add(dedupeKey);
		if (refKey && consumeRefCounter(pendingServerActionRefs, refKey)) {
			return;
		}
		if (refKey) {
			incrementRefCounter(pendingClientActionRefs, refKey);
		}

		if (name === 'spawn_session') {
			const label =
				(typeof args.name === 'string' && args.name.trim()) ||
				(typeof args.workspace === 'string' && args.workspace.trim()) ||
				(typeof args.folder === 'string' && args.folder.trim()) ||
				'session';
			const detail =
				typeof args.prompt === 'string' && args.prompt.trim()
					? args.prompt.trim()
					: undefined;
			const md = formatLiveActionNote({
				tool: name,
				title: `Spawned ${label}`,
				detail,
				ref: sessionId ? { kind: 'session', id: sessionId } : undefined,
			});
			emitLiveNote(`vc-tool-${state.callId || 'call'}-${toolCallId}`, md);
			return;
		}

		const target =
			(typeof args.name === 'string' && args.name.trim()) ||
			sessionId ||
			'session';
		const msgText =
			(typeof args.message === 'string' && args.message.trim()) ||
			(typeof args.text === 'string' && args.text.trim()) ||
			'';
		const md = formatLiveActionNote({
			tool: name,
			title: `Sent message to ${target}`,
			detail: msgText || undefined,
			ref: sessionId ? { kind: 'session', id: sessionId } : undefined,
		});
		emitLiveNote(`vc-tool-${state.callId || 'call'}-${toolCallId}`, md);
	};

	const stableArgsKey = (
		tool: string,
		args: Record<string, unknown>,
	): string => {
		const sorted: Record<string, unknown> = {};
		for (const k of Object.keys(args).sort()) {
			if (k === 'revision') continue;
			sorted[k] = args[k];
		}
		return `${tool}:${JSON.stringify(sorted)}`;
	};

	const requiresLocalConfirmation = (
		tool: string,
		args: Record<string, unknown>,
	): boolean => {
		if (args.destructive === true) return true;
		if (
			tool === 'spawn_session' &&
			(args.bypass === true ||
				args.no_sandbox === true ||
				args.noSandbox === true)
		) {
			return true;
		}
		return false;
	};

	const consumeApproval = (
		tool: string,
		args: Record<string, unknown>,
	): boolean => {
		const key = stableArgsKey(tool, args);
		const count = approvedConfirmations.get(key) ?? 0;
		if (count <= 0) return false;
		if (count === 1) approvedConfirmations.delete(key);
		else approvedConfirmations.set(key, count - 1);
		return true;
	};

	const currentRooms = (): RoomInfo[] =>
		options.getRooms?.() ?? options.roomsRef?.value ?? [];

	const stopDurationTimer = () => {
		if (durationTimer) {
			clearInterval(durationTimer);
			durationTimer = null;
		}
	};

	const startDurationTimer = () => {
		stopDurationTimer();
		if (startedAtMs === 0) {
			startedAtMs = Date.now();
			state.durationSec = 0;
		}
		durationTimer = setInterval(() => {
			state.durationSec = Math.max(
				0,
				Math.floor((Date.now() - startedAtMs) / 1000),
			);
		}, 1000);
	};

	const captureAndSendScreenFrame = async (
		trigger: ScreenFrameTrigger,
	): Promise<boolean> => {
		if (state.phase !== 'connected' || state.screenShareMode === 'off') {
			return false;
		}
		if (inFlightScreenCapture) {
			if (trigger !== 'speech_start') {
				queuedScreenTrigger = trigger;
			}
			return inFlightScreenCapture;
		}
		const activeGen = callGen;
		let run: Promise<boolean> | null = null;
		run = (async () => {
			let lastCaptureOk = false;
			let nextTrigger: ScreenFrameTrigger | null = trigger;
			let iterations = 0;
			try {
				while (
					nextTrigger &&
					iterations < MAX_CAPTURE_ITERATIONS &&
					activeGen === callGen &&
					state.phase === 'connected' &&
					state.screenShareMode !== 'off'
				) {
					iterations += 1;
					const curTrigger: ScreenFrameTrigger = nextTrigger;
					nextTrigger = null;
					const captureRev = state.screenRevision;
					lastCaptureOk = false;
					try {
						const frame = await screenAssist.captureFrame(curTrigger);
						const currentMode = state.screenShareMode as ScreenShareMode;
						if (
							activeGen !== callGen ||
							state.phase !== 'connected' ||
							currentMode === 'off'
						) {
							break;
						}
						if (state.screenRevision !== captureRev) {
							if (queuedScreenTrigger) {
								nextTrigger = queuedScreenTrigger;
								queuedScreenTrigger = null;
							}
							continue;
						}
						state.screenError = '';
						activeClient.sendScreenFrame({
							trigger: curTrigger,
							revision: captureRev,
							mode: currentMode,
							mime: 'image/jpeg',
							data_b64: frame.data_b64,
							width: frame.width,
							height: frame.height,
							app_name: frame.app_name,
							window_title: frame.window_title,
							ax_elements: frame.ax_elements,
						});
						lastCaptureOk = true;
					} catch (err) {
						const msg = err instanceof Error ? err.message : String(err);
						if (msg.includes('excluded_app')) {
							state.screenError = 'excluded_app';
						} else if (!msg.includes('screen_share_off')) {
							state.screenError = msg;
						}
					}
					if (queuedScreenTrigger) {
						nextTrigger = queuedScreenTrigger;
						queuedScreenTrigger = null;
					}
				}
				return lastCaptureOk;
			} finally {
				queuedScreenTrigger = null;
				if (inFlightScreenCapture === run) {
					inFlightScreenCapture = null;
				}
			}
		})();
		inFlightScreenCapture = run;
		return run;
	};

	const setScreenShareMode = async (mode: ScreenShareMode): Promise<void> => {
		try {
			const status = await screenAssist.setMode(mode);
			state.screenShareMode = status.mode;
			state.screenRevision = status.revision;
			state.screenError = '';
			if (state.phase === 'connected') {
				activeClient.sendScreenMode(status.mode, status.revision);
				if (status.mode !== 'off') {
					const trigger: ScreenFrameTrigger =
						status.mode === 'do' ? 'mode_change' : 'manual';
					void captureAndSendScreenFrame(trigger);
				}
			}
		} catch (err) {
			state.screenError = err instanceof Error ? err.message : String(err);
		}
	};

	const toggleScreenShare = async (): Promise<void> => {
		const next: ScreenShareMode =
			state.screenShareMode === 'off' ? 'show_me' : 'off';
		await setScreenShareMode(next);
	};

	const refreshScreenFrame = async (): Promise<boolean> =>
		captureAndSendScreenFrame('manual');

	const handleScreenAssistKilled = (revision: number) => {
		lastKilledRevision = Math.max(lastKilledRevision, revision);
		state.screenShareMode = 'off';
		if (revision > state.screenRevision) {
			state.screenRevision = revision;
		}
		state.screenError = 'killed';
		if (state.phase === 'connected') {
			activeClient.sendScreenKilled(revision, 'escape_kill_switch');
			activeClient.sendScreenMode('off', revision);
		}
	};

	const killScreenAssist = async (): Promise<void> => {
		try {
			const status = await screenAssist.kill();
			handleScreenAssistKilled(status.revision);
		} catch {
			handleScreenAssistKilled(state.screenRevision + 1);
		}
	};

	const teardownScreenAssist = () => {
		unlistenScreenKilled?.();
		unlistenScreenKilled = null;
		if (state.screenShareMode !== 'off') {
			state.screenShareMode = 'off';
			void screenAssist.setMode('off').catch(() => undefined);
		}
		state.screenError = '';
	};

	const onSpeechStart = () => {
		if (state.phase === 'connected' && state.screenShareMode !== 'off') {
			void captureAndSendScreenFrame('speech_start');
		}
	};

	const audio =
		options.audioEngine ??
		new VoiceAudioEngine({
			onAudioChunk: (b64) => activeClient.sendAudio(b64),
			onBargeIn: () => {
				if (state.screenShareMode !== 'off') {
					void screenAssist
						.cancel()
						.then((s) => {
							state.screenRevision = s.revision;
						})
						.catch(() => undefined);
				}
				activeClient.sendBargeIn();
			},
			onSpeechStart,
			onInputLevel: (level) => {
				state.inputLevel = Math.min(1, level * 6);
			},
		});

	const isTransportGenActive = (gen: number): boolean =>
		gen === callGen || (endingCallGen !== 0 && gen === endingCallGen);

	const handleServerMessage = (
		msg: ServerWireMessage,
		msgGen: number,
		msgClient: VoiceCallClient,
	) => {
		if (!isTransportGenActive(msgGen)) return;
		if (endingCallGen !== 0 && msg.type !== 'call.summary') return;
		switch (msg.type) {
			case 'call.ready':
				state.callId = msg.call_id;
				state.provider = msg.provider;
				state.error = '';
				startDurationTimer();
				if (state.muted) {
					msgClient.sendMute(true);
				}
				if (state.screenShareMode !== 'off') {
					msgClient.sendScreenMode(state.screenShareMode, state.screenRevision);
				}
				void refreshDevices();
				flushOriginRoomReplies();
				break;

			case 'state':
				state.agentState = msg.state;
				audio.setAssistantSpeaking(msg.state === 'speaking');
				break;

			case 'audio.delta':
				audio.enqueuePlayback(msg.pcm16_b64);
				break;

			case 'audio.clear':
				audio.clearPlayback();
				break;

			case 'transcript.delta': {
				const existing = state.transcript.find(
					(t) => t.item_id === msg.item_id && t.role === msg.role,
				);
				if (existing) {
					existing.text = msg.final ? msg.text : existing.text + msg.text;
					existing.final = msg.final;
				} else {
					state.transcript.push({
						item_id: msg.item_id,
						role: msg.role,
						text: msg.text,
						final: msg.final,
						ts_ms: Date.now(),
					});
					if (state.transcript.length > 80) {
						state.transcript.splice(0, state.transcript.length - 80);
					}
				}
				if (
					msg.role === 'user' &&
					msg.final &&
					state.screenShareMode === 'do' &&
					msg.text.trim()
				) {
					const activeGen = msgGen;
					const spoken = msg.text.trim();
					void screenAssist
						.tryLocalCommand(spoken)
						.then((outcome) => {
							if (activeGen !== callGen) return;
							if (outcome.matched && outcome.result?.ok) {
								state.screenRevision = outcome.result.revision;
								msgClient.sendBargeIn();
								const summary =
									outcome.action?.kind === 'click'
										? `click "${outcome.action.label ?? outcome.action.element_id ?? ''}"`
										: outcome.action?.kind === 'open_app'
											? `open_app "${outcome.action.app_name ?? ''}"`
											: outcome.action?.kind === 'scroll'
												? `scroll dy=${outcome.action.dy ?? 0}`
												: spoken;
								msgClient.sendContextUpdate([
									{
										role: 'tool',
										text: `[LOCAL ACTION EXECUTED] ${summary} (revision ${outcome.result.revision}). Already done locally — do not repeat this action.`,
										ts_ms: Date.now(),
									},
								]);
								void captureAndSendScreenFrame('post_action');
							}
						})
						.catch(() => undefined);
				}
				break;
			}

			case 'screen.cancel': {
				void screenAssist
					.cancel(msg.revision)
					.then((status) => {
						if (msgGen === callGen) {
							state.screenRevision = status.revision;
						}
					})
					.catch(() => undefined);
				break;
			}

			case 'tool.request': {
				state.agentState = 'tool_call';
				const activeGen = msgGen;
				const reqCallId = state.callId || 'call';
				let pending = toolResultCache.get(msg.tool_call_id);
				if (!pending) {
					if (
						requiresLocalConfirmation(msg.name, msg.args) &&
						!consumeApproval(msg.name, msg.args)
					) {
						pending = Promise.resolve({
							ok: false,
							error:
								'Explicit user confirmation required before executing destructive tool',
						});
					} else {
						const rawPostToChat =
							options.toolDeps?.postToChat ??
							(options.onPostNote
								? ({ markdown }: { markdown: string }) => {
										emitLiveNote(
											`vc-note-${reqCallId}-${msg.tool_call_id}`,
											markdown,
										);
									}
								: undefined);
						const postToChat = rawPostToChat
							? async (note: { markdown: string; title?: string }) => {
									if (activeGen !== callGen) return;
									await rawPostToChat(note);
								}
							: undefined;
						const effectiveDeps: Partial<VoiceToolBridgeDeps> = {
							...options.toolDeps,
							activeRoom: () => originRoomRef.value,
							...(postToChat ? { postToChat } : {}),
						};
						if (msg.name === 'screen_highlight') {
							pending = (async (): Promise<ToolExecutionResult> => {
								if (state.screenShareMode === 'off') {
									return { ok: false, error: 'Screen sharing is off' };
								}
								try {
									await screenAssist.highlight({
										x: Number(msg.args.x ?? 0),
										y: Number(msg.args.y ?? 0),
										w: Number(msg.args.w ?? 0),
										h: Number(msg.args.h ?? 0),
										label:
											typeof msg.args.label === 'string' ? msg.args.label : '',
										elementId:
											typeof msg.args.element_id === 'string'
												? msg.args.element_id
												: undefined,
									});
									return { ok: true, data: { highlighted: true } };
								} catch (err) {
									return {
										ok: false,
										error: err instanceof Error ? err.message : String(err),
									};
								}
							})();
						} else if (msg.name === 'screen_action') {
							const runAction = async (): Promise<ToolExecutionResult> => {
								if (activeGen !== callGen) {
									return { ok: false, error: 'Call ended' };
								}
								if (state.screenShareMode !== 'do') {
									return {
										ok: false,
										error:
											state.screenError === 'killed'
												? 'killed'
												: 'Screen control requires Do mode',
									};
								}
								if (
									typeof msg.args.revision === 'number' &&
									Number.isFinite(msg.args.revision) &&
									msg.args.revision <= lastKilledRevision
								) {
									return {
										ok: false,
										error: 'killed',
									};
								}
								try {
									if (inFlightScreenCapture) {
										await inFlightScreenCapture.catch(() => false);
									}
									if (
										activeGen !== callGen ||
										(state.screenShareMode as ScreenShareMode) !== 'do'
									) {
										return {
											ok: false,
											error:
												state.screenError === 'killed'
													? 'killed'
													: 'Screen control requires Do mode',
										};
									}
									const rev =
										typeof msg.args.revision === 'number' &&
										Number.isFinite(msg.args.revision) &&
										msg.args.revision >= state.screenRevision
											? msg.args.revision
											: state.screenRevision;
									let res = await screenAssist.executeAction({
										...msg.args,
										revision: rev,
									});
									if (
										activeGen === callGen &&
										res.revision > state.screenRevision
									) {
										state.screenRevision = res.revision;
									}
									if (
										!res.ok &&
										activeGen === callGen &&
										(state.screenShareMode as ScreenShareMode) === 'do' &&
										(res.error === 'no_capture' ||
											res.error === 'stale_revision' ||
											res.error === 'target_changed')
									) {
										const prevError = res.error;
										const captured =
											await captureAndSendScreenFrame('stale_recovery');
										if (
											!captured &&
											(state.screenError === 'excluded_app' ||
												state.screenError === 'killed')
										) {
											return {
												ok: false,
												data: {
													screen_changed: false,
													revision: state.screenRevision,
												},
												error: state.screenError,
											};
										}
										if (
											captured &&
											prevError === 'no_capture' &&
											activeGen === callGen &&
											(state.screenShareMode as ScreenShareMode) === 'do'
										) {
											res = await screenAssist.executeAction({
												...msg.args,
												revision: state.screenRevision,
											});
											if (
												activeGen === callGen &&
												res.revision > state.screenRevision
											) {
												state.screenRevision = res.revision;
											}
										}
									}
									if (res.ok && activeGen === callGen) {
										void captureAndSendScreenFrame('post_action');
									}
									return {
										ok: res.ok,
										data: {
											screen_changed: res.screen_changed,
											revision: res.revision,
										},
										...(res.error ? { error: res.error } : {}),
									};
								} catch (err) {
									return {
										ok: false,
										error: err instanceof Error ? err.message : String(err),
									};
								}
							};
							const queued = screenActionQueue.then(runAction, runAction);
							screenActionQueue = queued.then(
								() => undefined,
								() => undefined,
							);
							pending = queued;
						} else {
							pending = executeVoiceTool(msg.name, msg.args, effectiveDeps);
						}
					}
					toolResultCache.set(msg.tool_call_id, pending);
					void pending.then((res) => {
						if (activeGen === callGen && res.ok) {
							if (msg.name === 'send_to_session') {
								const rec = (
									res.data && typeof res.data === 'object' ? res.data : {}
								) as Record<string, unknown>;
								const sid =
									typeof rec.session_id === 'string' && rec.session_id.trim()
										? rec.session_id.trim()
										: typeof msg.args.session_id === 'string' &&
											  msg.args.session_id.trim()
											? msg.args.session_id.trim()
											: '';
								if (sid) {
									delegatedSessionIds.add(sid);
								}
							}
							postClientToolLiveAction(
								msg.tool_call_id,
								msg.name,
								msg.args,
								res.data,
							);
						}
					});
				}
				void pending.then((res) => {
					if (activeGen !== callGen) return;
					msgClient.sendToolResult(
						msg.tool_call_id,
						res.ok,
						res.data,
						res.error,
					);
				});
				break;
			}

			case 'confirm.request': {
				const req: VoiceConfirmRequest = {
					confirm_id: msg.confirm_id,
					tool: msg.tool,
					summary: msg.summary,
					args: msg.args,
				};
				if (!pendingConfirmQueue.some((c) => c.confirm_id === req.confirm_id)) {
					pendingConfirmQueue.push(req);
				}
				state.pendingConfirm = pendingConfirmQueue[0] ?? null;
				break;
			}

			case 'action.card': {
				const idx = state.actions.findIndex(
					(a) => a.action_id === msg.action_id,
				);
				const card: VoiceActionCard = {
					action_id: msg.action_id,
					tool: msg.tool,
					status: msg.status,
					title: msg.title,
					detail: msg.detail,
					ref: msg.ref,
				};
				if (idx >= 0) {
					state.actions.splice(idx, 1, card);
				} else {
					state.actions.push(card);
				}
				if (card.status === 'denied') {
					const qIdx = pendingConfirmQueue.findIndex(
						(c) => c.confirm_id === card.action_id,
					);
					if (qIdx >= 0) {
						pendingConfirmQueue.splice(qIdx, 1);
						state.pendingConfirm = pendingConfirmQueue[0] ?? null;
					}
				}
				if (card.status === 'done' && LIVE_ACTION_TOOLS.has(card.tool)) {
					const cardKey = `card:${card.action_id}`;
					const refKey = card.ref?.id ? `ref:${card.tool}:${card.ref.id}` : '';
					if (!postedLiveActions.has(cardKey)) {
						postedLiveActions.add(cardKey);
						if (
							!refKey ||
							!consumeRefCounter(pendingClientActionRefs, refKey)
						) {
							if (refKey) {
								incrementRefCounter(pendingServerActionRefs, refKey);
							}
							const md = formatLiveActionNote({
								tool: card.tool,
								title: card.title,
								detail: card.detail,
								ref: card.ref,
							});
							emitLiveNote(
								`vc-act-${state.callId || 'call'}-${card.action_id}`,
								md,
							);
						}
					}
				}
				break;
			}

			case 'call.summary':
				emitCallSummaryOnce(msg, msgGen, originRoomRef.value);
				break;

			case 'error':
				state.error = msg.message || msg.code;
				break;
		}
	};

	const ensureWsAudioStarted = async (gen: number): Promise<void> => {
		if (gen !== callGen) return;
		if (audio.isRunning?.()) return;
		if (inFlightAudioStart) {
			await inFlightAudioStart.catch(() => undefined);
			if (gen !== callGen || audio.isRunning?.()) return;
		}
		let audioStartRun: Promise<void> | null = null;
		audioStartRun = (async () => {
			try {
				await audio.start({
					inputDeviceId: state.selectedInputId || undefined,
					outputDeviceId: state.selectedOutputId || undefined,
				});
				if (gen !== callGen) {
					await audio.stop().catch(() => undefined);
					return;
				}
				audio.setMuted(state.muted);
				await refreshDevices();
				if (gen !== callGen) {
					await audio.stop().catch(() => undefined);
				}
			} finally {
				if (inFlightAudioStart === audioStartRun) {
					inFlightAudioStart = null;
				}
			}
		})();
		inFlightAudioStart = audioStartRun;
		await audioStartRun;
	};

	const usesDefaultWebRtcTransport = !options.createTransport;

	const createClientForGen = (gen: number): VoiceCallClient => {
		const rawCreateTransport =
			options.createTransport ??
			(() =>
				createWebRtcVoiceTransport({
					apiBase: options.apiBase,
					getInputDeviceId: () => state.selectedInputId || undefined,
					getOutputDeviceId: () => state.selectedOutputId || undefined,
					getMuted: () => state.muted,
					onInputLevel: (level) => {
						if (gen === callGen) {
							state.inputLevel = Math.min(1, level * 6);
						}
					},
					onFallbackActivated: () => ensureWsAudioStarted(gen),
				}));

		const createGenerationBoundTransport = (): VoiceCallTransport => {
			const inner = rawCreateTransport();
			return {
				async connect(handlers) {
					await inner.connect({
						onMessage: (raw) => {
							if (!isTransportGenActive(gen)) return;
							handlers.onMessage(raw);
						},
						onClose: (info) => {
							if (!isTransportGenActive(gen)) return;
							handlers.onClose(info);
						},
					});
					if (gen !== callGen) {
						await inner.close().catch(() => undefined);
					}
				},
				async send(raw) {
					if (!isTransportGenActive(gen)) return;
					await inner.send(raw);
				},
				async close() {
					await inner.close();
				},
				...(inner.setInputDevice
					? { setInputDevice: (id: string) => inner.setInputDevice!(id) }
					: {}),
				...(inner.setOutputDevice
					? { setOutputDevice: (id: string) => inner.setOutputDevice!(id) }
					: {}),
				...(inner.isWebRtcActive
					? { isWebRtcActive: () => inner.isWebRtcActive!() }
					: {}),
			};
		};

		const instance = new VoiceCallClient(createGenerationBoundTransport, {
			onPhaseChange: (phase) => {
				if (!isTransportGenActive(gen)) return;
				state.phase = phase;
				if (phase === 'connected') {
					flushOriginRoomReplies();
				}
				if (phase === 'reconnecting') {
					pendingConfirmQueue.length = 0;
					state.pendingConfirm = null;
				}
				if (phase === 'idle' || phase === 'error') {
					if (endingCallGen === 0) {
						emitCallSummaryOnce(null, gen, originRoomRef.value);
					}
					stopDurationTimer();
					startedAtMs = 0;
					audio.setAssistantSpeaking(false);
					state.inputLevel = 0;
					pendingConfirmQueue.length = 0;
					state.pendingConfirm = null;
					teardownScreenAssist();
					void audio.stop();
				}
			},
			onServerMessage: (msg) => handleServerMessage(msg, gen, instance),
			onError: (message) => {
				if (!isTransportGenActive(gen)) return;
				state.error = message;
			},
		});
		return instance;
	};

	let activeClient: VoiceCallClient = createClientForGen(0);

	const refreshDevices = async () => {
		const { inputs, outputs } = await audio.listDevices();
		state.inputDevices = inputs;
		state.outputDevices = outputs;
	};

	const startCall = async (
		params: VoiceCallStartParams & { originRoom?: RoomRef | null } = {},
	) => {
		if (endingPromise) {
			await endingPromise;
		}
		if (state.phase !== 'idle' && state.phase !== 'error') return;
		const gen = ++callGen;
		endingCallGen = 0;
		state.phase = 'connecting';
		state.error = '';
		state.transcript = [];
		state.actions = [];
		pendingConfirmQueue.length = 0;
		state.pendingConfirm = null;
		state.muted = false;
		audio.setMuted(false);
		startedAtMs = 0;
		state.durationSec = 0;
		state.agentState = 'listening';
		state.screenShareMode = 'off';
		state.screenError = '';
		lastKilledRevision = 0;
		screenActionQueue = Promise.resolve();
		summaryHandled = false;
		unlistenScreenKilled?.();
		unlistenScreenKilled = null;
		void screenAssist
			.onKilled(({ revision }) => {
				if (gen === callGen) {
					handleScreenAssistKilled(revision);
				}
			})
			.then((fn) => {
				if (gen !== callGen) {
					fn();
					return;
				}
				unlistenScreenKilled = fn;
			})
			.catch(() => undefined);
		originRoomRef.value = params.originRoom ?? null;
		emittedEvents.clear();
		seenContextFingerprints.clear();
		seenContextFallbackKeys.clear();
		baselineMessageIds.clear();
		baselineTailId = null;
		contextUpdatesSent = 0;
		contextCharsSent = 0;
		postedLiveActions.clear();
		pendingClientActionRefs.clear();
		pendingServerActionRefs.clear();
		toolResultCache.clear();
		approvedConfirmations.clear();
		delegatedSessionIds.clear();
		const initialRooms = currentRooms();
		lastSessionSnapshot = snapshotSessions(initialRooms);
		if (originRoomRef.value) {
			const originKey = roomKey(originRoomRef.value);
			const baselineMsgs = options.getRoomMessages?.(originRoomRef.value) ?? [];
			for (const m of baselineMsgs) {
				if (m.id) {
					baselineMessageIds.add(m.id);
					const formatted = formatChatMessageForVoiceContext(
						m,
						VOICE_CONTEXT_MESSAGE_MAX_CHARS,
					);
					seenContextFingerprints.set(
						m.id,
						formatted ? `${formatted.role}|${formatted.text}` : '',
					);
					baselineTailId = m.id;
				}
			}
			const originInfo = initialRooms.find(
				(r) => roomKey(r.room) === originKey,
			);
			if (originInfo?.last?.id) {
				baselineMessageIds.add(originInfo.last.id);
				const formatted = formatChatMessageForVoiceContext(
					originInfo.last,
					VOICE_CONTEXT_MESSAGE_MAX_CHARS,
				);
				seenContextFingerprints.set(
					originInfo.last.id,
					formatted ? `${formatted.role}|${formatted.text}` : '',
				);
				if (!baselineTailId) {
					baselineTailId = originInfo.last.id;
				}
			}
		}

		try {
			if (!usesDefaultWebRtcTransport) {
				await ensureWsAudioStarted(gen);
				if (gen !== callGen) return;
			}
			const { originRoom: _ignored, ...wireParams } = params;
			const nextClient = createClientForGen(gen);
			activeClient = nextClient;
			const startedCallId = await nextClient.start(wireParams);
			if (gen !== callGen) {
				await nextClient.destroy().catch(() => undefined);
				return;
			}
			state.callId = startedCallId;
		} catch (err) {
			if (gen === callGen) {
				await audio.stop().catch(() => undefined);
				await activeClient.destroy().catch(() => undefined);
				state.phase = 'error';
				state.error = err instanceof Error ? err.message : String(err);
			}
		}
	};

	const endCall = (): Promise<void> => {
		if (endingPromise) return endingPromise;
		const prevGen = callGen;
		const capturedRoom = originRoomRef.value;
		const clientToEnd = activeClient;
		const hadActiveCall =
			state.phase === 'connected' ||
			state.phase === 'reconnecting' ||
			state.transcript.length > 0 ||
			state.actions.length > 0;
		endingCallGen = hadActiveCall ? prevGen : 0;
		callGen += 1;
		stopDurationTimer();
		startedAtMs = 0;
		pendingConfirmQueue.length = 0;
		state.pendingConfirm = null;
		teardownScreenAssist();

		let run: Promise<void> | null = null;
		run = (async () => {
			let summary: VoiceCallSummary | null = null;
			try {
				await audio.stop().catch(() => undefined);
				summary = await clientToEnd.hangup().catch(() => null);
			} finally {
				emitCallSummaryOnce(summary, prevGen, capturedRoom);
				if (endingCallGen === prevGen) {
					endingCallGen = 0;
				}
				state.phase = 'idle';
				state.inputLevel = 0;
				if (endingPromise === run) {
					endingPromise = null;
				}
			}
		})();
		endingPromise = run;
		return run;
	};

	const toggleMute = () => {
		const next = !state.muted;
		state.muted = next;
		audio.setMuted(next);
		activeClient.sendMute(next);
	};

	const respondConfirm = (approved: boolean) => {
		const req = pendingConfirmQueue.shift() ?? null;
		state.pendingConfirm = pendingConfirmQueue[0] ?? null;
		if (!req) return;
		if (approved) {
			const key = stableArgsKey(req.tool, req.args);
			approvedConfirmations.set(key, (approvedConfirmations.get(key) ?? 0) + 1);
		}
		activeClient.sendConfirmResponse(req.confirm_id, approved);
	};

	const setInputDevice = async (deviceId: string) => {
		state.selectedInputId = deviceId;
		if (activeClient.isWebRtcActive()) {
			await activeClient.setInputDevice(deviceId);
		} else {
			await audio.setInputDevice(deviceId);
		}
	};

	const setOutputDevice = async (deviceId: string) => {
		state.selectedOutputId = deviceId;
		if (activeClient.isWebRtcActive()) {
			await activeClient.setOutputDevice(deviceId);
		} else {
			await audio.setOutputDevice(deviceId);
		}
	};

	const relayActiveRoomMessages = (room: RoomRef, messages: ChatMessage[]) => {
		if (state.phase !== 'connected' && state.phase !== 'reconnecting') return;
		const activeOrigin = originRoomRef.value;
		if (!activeOrigin) return;
		const originKey = roomKey(activeOrigin);
		if (roomKey(room) !== originKey) return;

		let startIndex = 0;
		const tailIdx = baselineTailId
			? messages.findIndex((m) => m.id === baselineTailId)
			: -1;
		if (tailIdx >= 0) {
			for (let i = 0; i <= tailIdx; i++) {
				const m = messages[i];
				if (m.id && !seenContextFingerprints.has(m.id)) {
					const formatted = formatChatMessageForVoiceContext(
						m,
						VOICE_CONTEXT_MESSAGE_MAX_CHARS,
					);
					seenContextFingerprints.set(
						m.id,
						formatted ? `${formatted.role}|${formatted.text}` : '',
					);
				}
			}
			startIndex = tailIdx + 1;
		}

		const candidates: ChatMessage[] = [];
		// Include baseline decision/poll cards if their state changed during the call
		if (tailIdx >= 0) {
			for (let i = 0; i <= tailIdx; i++) {
				const m = messages[i];
				if (m.id && (m.decision || m.poll) && baselineMessageIds.has(m.id)) {
					candidates.push(m);
				}
			}
		}
		for (let i = startIndex; i < messages.length; i++) {
			candidates.push(messages[i]);
		}

		const toSend: VoiceContextUpdateMessage[] = [];
		for (const m of candidates) {
			const formatted = formatChatMessageForVoiceContext(
				m,
				VOICE_CONTEXT_MESSAGE_MAX_CHARS,
			);
			if (!formatted) continue;
			const fingerprint = `${formatted.role}|${formatted.text}`;
			if (m.id) {
				const prev = seenContextFingerprints.get(m.id);
				if (prev !== undefined && prev === fingerprint) {
					continue;
				}
				seenContextFingerprints.set(m.id, fingerprint);
			} else {
				const fbKey = `${formatted.ts_ms ?? 0}|${fingerprint}`;
				if (seenContextFallbackKeys.has(fbKey)) continue;
				seenContextFallbackKeys.add(fbKey);
			}
			toSend.push(formatted);
		}

		if (toSend.length === 0) return;

		let batch: VoiceContextUpdateMessage[] = [];
		let batchChars = 0;
		const flushBatch = () => {
			if (batch.length === 0) return;
			if (
				contextUpdatesSent >= MAX_CONTEXT_UPDATES_PER_CALL ||
				contextCharsSent + batchChars > MAX_CONTEXT_CHARS_PER_CALL
			) {
				batch = [];
				batchChars = 0;
				return;
			}
			contextUpdatesSent += 1;
			contextCharsSent += batchChars;
			activeClient.sendContextUpdate(batch, originKey);
			batch = [];
			batchChars = 0;
		};

		for (const item of toSend) {
			const itemChars = item.role.length + item.text.length + 2;
			if (
				batch.length >= MAX_CONTEXT_BATCH_MESSAGES ||
				(batch.length > 0 && batchChars + itemChars > MAX_CONTEXT_BATCH_CHARS)
			) {
				flushBatch();
			}
			batch.push(item);
			batchChars += itemChars;
		}
		flushBatch();
	};

	const flushOriginRoomReplies = () => {
		const room = originRoomRef.value;
		if (!room) return;
		const msgs = options.getRoomMessages?.(room);
		if (msgs) {
			relayActiveRoomMessages(room, msgs);
		}
		const originKey = roomKey(room);
		const originInfo = currentRooms().find(
			(r) => roomKey(r.room) === originKey,
		);
		if (originInfo?.last) {
			relayActiveRoomMessages(originInfo.room, [originInfo.last]);
		}
	};

	const syncRoomMessages = (room: RoomRef, messages: ChatMessage[]) => {
		relayActiveRoomMessages(room, messages);
	};

	const stopMessagesWatch = options.getRoomMessages
		? watch(
				() => {
					const room = originRoomRef.value;
					const list = room ? options.getRoomMessages?.(room) : undefined;
					return list
						? list.map(
								(m) =>
									`${m.id}:${m.body_md ?? ''}:${m.decision?.closed ?? ''}:${m.poll?.closed ?? ''}:${m.poll?.picked ?? ''}`,
							)
						: undefined;
				},
				() => {
					const room = originRoomRef.value;
					const list = room ? options.getRoomMessages?.(room) : undefined;
					if (room && list) {
						relayActiveRoomMessages(room, list);
					}
				},
				{ flush: 'sync' },
			)
		: null;

	const syncRooms = (rooms: RoomInfo[]) => {
		const nextSnap = snapshotSessions(rooms);
		if (state.phase === 'connected' || state.phase === 'reconnecting') {
			const events = detectSessionTransitions(
				lastSessionSnapshot,
				nextSnap,
				emittedEvents,
				delegatedSessionIds,
			);
			for (const ev of events) {
				activeClient.sendSessionEvent(
					ev.session_id,
					ev.name,
					ev.event,
					ev.summary,
				);
			}
			const activeOrigin = originRoomRef.value;
			if (activeOrigin) {
				const originKey = roomKey(activeOrigin);
				const originInfo = rooms.find((r) => roomKey(r.room) === originKey);
				if (originInfo?.last) {
					relayActiveRoomMessages(originInfo.room, [originInfo.last]);
				}
			}
		}
		lastSessionSnapshot = nextSnap;
	};

	const clearError = () => {
		state.error = '';
		if (state.phase === 'error') {
			state.phase = 'idle';
		}
	};

	const dispose = async () => {
		stopMessagesWatch?.();
		emitCallSummaryOnce(null, callGen, originRoomRef.value);
		endingCallGen = 0;
		callGen += 1;
		stopDurationTimer();
		startedAtMs = 0;
		pendingConfirmQueue.length = 0;
		state.pendingConfirm = null;
		teardownScreenAssist();
		await audio.stop().catch(() => undefined);
		await activeClient.destroy().catch(() => undefined);
		state.phase = 'idle';
	};

	return {
		state,
		get client() {
			return activeClient;
		},
		audio,
		startCall,
		endCall,
		toggleMute,
		respondConfirm,
		refreshDevices,
		setInputDevice,
		setOutputDevice,
		syncRooms,
		syncRoomMessages,
		toggleScreenShare,
		setScreenShareMode,
		refreshScreenFrame,
		killScreenAssist,
		onSpeechStart,
		clearError,
		dispose,
	};
}
