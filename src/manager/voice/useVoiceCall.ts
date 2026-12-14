import { reactive, type Ref } from 'vue';
import type { RoomInfo, RoomRef } from '../types';
import { VoiceAudioEngine } from './audioEngine';
import {
	detectSessionTransitions,
	executeVoiceTool,
	formatCallSummaryMarkdown,
	snapshotSessions,
	type SessionSnapshot,
	type ToolExecutionResult,
	type VoiceToolBridgeDeps,
} from './toolBridge';
import type {
	AudioDeviceOption,
	ServerWireMessage,
	VoiceActionCard,
	VoiceAgentState,
	VoiceCallPhase,
	VoiceCallSummary,
	VoiceConfirmRequest,
	VoiceTranscriptItem,
} from './types';
import {
	createTauriVoiceTransport,
	VoiceCallClient,
	type VoiceCallStartParams,
	type VoiceCallTransport,
} from './voiceCallClient';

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
}

export interface UseVoiceCallOptions {
	apiBase?: string;
	createTransport?: () => VoiceCallTransport;
	audioEngine?: VoiceAudioEngine;
	toolDeps?: VoiceToolBridgeDeps;
	onSummary?: (
		summary: VoiceCallSummary,
		markdown: string,
		originRoom: RoomRef | null,
	) => void;
	roomsRef?: Ref<RoomInfo[]>;
	getRooms?: () => RoomInfo[];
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
	});

	let durationTimer: ReturnType<typeof setInterval> | null = null;
	let startedAtMs = 0;
	let lastSessionSnapshot = new Map<string, SessionSnapshot>();
	const emittedEvents = new Set<string>();
	const toolResultCache = new Map<string, Promise<ToolExecutionResult>>();
	const approvedConfirmations = new Map<string, number>();
	let summaryHandled = false;
	let callGen = 0;
	let originRoom: RoomRef | null = null;

	const stableArgsKey = (tool: string, args: Record<string, unknown>): string => {
		const sorted: Record<string, unknown> = {};
		for (const k of Object.keys(args).sort()) {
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
		startedAtMs = Date.now();
		state.durationSec = 0;
		durationTimer = setInterval(() => {
			state.durationSec = Math.max(
				0,
				Math.floor((Date.now() - startedAtMs) / 1000),
			);
		}, 1000);
	};

	const audio =
		options.audioEngine ??
		new VoiceAudioEngine({
			onAudioChunk: (b64) => client.sendAudio(b64),
			onBargeIn: () => client.sendBargeIn(),
			onInputLevel: (level) => {
				state.inputLevel = Math.min(1, level * 6);
			},
		});

	const handleServerMessage = (msg: ServerWireMessage) => {
		switch (msg.type) {
			case 'call.ready':
				state.callId = msg.call_id;
				state.provider = msg.provider;
				state.error = '';
				startDurationTimer();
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
				break;
			}

			case 'tool.request': {
				state.agentState = 'tool_call';
				let pending = toolResultCache.get(msg.tool_call_id);
				if (!pending) {
					if (
						requiresLocalConfirmation(msg.name, msg.args) &&
						!consumeApproval(msg.name, msg.args)
					) {
						pending = Promise.resolve({
							ok: false,
							error: 'Explicit user confirmation required before executing destructive tool',
						});
					} else {
						pending = executeVoiceTool(msg.name, msg.args, options.toolDeps);
					}
					toolResultCache.set(msg.tool_call_id, pending);
				}
				void pending.then((res) => {
					client.sendToolResult(
						msg.tool_call_id,
						res.ok,
						res.data,
						res.error,
					);
				});
				break;
			}

			case 'confirm.request':
				state.pendingConfirm = {
					confirm_id: msg.confirm_id,
					tool: msg.tool,
					summary: msg.summary,
					args: msg.args,
				};
				break;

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
				break;
			}

			case 'call.summary':
				if (!summaryHandled) {
					summaryHandled = true;
					const md = formatCallSummaryMarkdown(msg);
					options.onSummary?.(msg, md, originRoom);
				}
				break;

			case 'error':
				state.error = msg.message || msg.code;
				break;
		}
	};

	const client = new VoiceCallClient(
		options.createTransport ??
			(() => createTauriVoiceTransport({ apiBase: options.apiBase })),
		{
			onPhaseChange: (phase) => {
				state.phase = phase;
				if (phase === 'idle' || phase === 'error') {
					stopDurationTimer();
					audio.setAssistantSpeaking(false);
					state.inputLevel = 0;
					state.pendingConfirm = null;
					void audio.stop();
				}
			},
			onServerMessage: handleServerMessage,
			onError: (message) => {
				state.error = message;
			},
		},
	);

	const refreshDevices = async () => {
		const { inputs, outputs } = await audio.listDevices();
		state.inputDevices = inputs;
		state.outputDevices = outputs;
	};

	const startCall = async (
		params: VoiceCallStartParams & { originRoom?: RoomRef | null } = {},
	) => {
		if (state.phase !== 'idle' && state.phase !== 'error') return;
		const gen = ++callGen;
		state.phase = 'connecting';
		state.error = '';
		state.transcript = [];
		state.actions = [];
		state.pendingConfirm = null;
		state.muted = false;
		state.agentState = 'listening';
		summaryHandled = false;
		originRoom = params.originRoom ?? null;
		emittedEvents.clear();
		toolResultCache.clear();
		approvedConfirmations.clear();
		lastSessionSnapshot = snapshotSessions(currentRooms());

		try {
			await audio.start({
				inputDeviceId: state.selectedInputId || undefined,
				outputDeviceId: state.selectedOutputId || undefined,
			});
			if (gen !== callGen) return;
			await refreshDevices();
			if (gen !== callGen) return;
			const { originRoom: _ignored, ...wireParams } = params;
			state.callId = await client.start(wireParams);
		} catch (err) {
			if (gen === callGen) {
				await audio.stop();
				await client.destroy();
				state.phase = 'error';
				state.error = err instanceof Error ? err.message : String(err);
			}
		}
	};

	const endCall = async () => {
		callGen += 1;
		stopDurationTimer();
		state.pendingConfirm = null;
		await audio.stop();
		const summary = await client.hangup();
		state.phase = 'idle';
		if (summary && !summaryHandled) {
			summaryHandled = true;
			options.onSummary?.(
				summary,
				formatCallSummaryMarkdown(summary),
				originRoom,
			);
		}
		state.inputLevel = 0;
	};

	const toggleMute = () => {
		const next = !state.muted;
		state.muted = next;
		audio.setMuted(next);
		client.sendMute(next);
	};

	const respondConfirm = (approved: boolean) => {
		const req = state.pendingConfirm;
		if (!req) return;
		state.pendingConfirm = null;
		if (approved) {
			const key = stableArgsKey(req.tool, req.args);
			approvedConfirmations.set(key, (approvedConfirmations.get(key) ?? 0) + 1);
		}
		client.sendConfirmResponse(req.confirm_id, approved);
	};

	const setInputDevice = async (deviceId: string) => {
		state.selectedInputId = deviceId;
		await audio.setInputDevice(deviceId);
	};

	const setOutputDevice = async (deviceId: string) => {
		state.selectedOutputId = deviceId;
		await audio.setOutputDevice(deviceId);
	};

	const syncRooms = (rooms: RoomInfo[]) => {
		const nextSnap = snapshotSessions(rooms);
		if (state.phase === 'connected' || state.phase === 'reconnecting') {
			const events = detectSessionTransitions(
				lastSessionSnapshot,
				nextSnap,
				emittedEvents,
			);
			for (const ev of events) {
				client.sendSessionEvent(ev.session_id, ev.name, ev.event, ev.summary);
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
		callGen += 1;
		stopDurationTimer();
		await audio.stop();
		await client.destroy();
		state.phase = 'idle';
	};

	return {
		state,
		client,
		audio,
		startCall,
		endCall,
		toggleMute,
		respondConfirm,
		refreshDevices,
		setInputDevice,
		setOutputDevice,
		syncRooms,
		clearError,
		dispose,
	};
}
