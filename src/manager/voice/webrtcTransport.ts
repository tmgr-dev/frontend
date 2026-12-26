import { parseStoredToken, TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import type {
	AxElement,
	ClientWireMessage,
	ServerWireMessage,
	VoiceActionCard,
	VoiceCallContext,
} from './types';
import {
	createTauriVoiceTransport,
	isTokenNearExpiry,
	refreshStoredVoiceToken,
	type VoiceCallTransport,
	type VoiceTransportHandlers,
} from './voiceCallClient';

export interface EphemeralWebRtcSession {
	client_secret: string;
	expires_at: number;
	model: string;
	webrtc_url: string;
	provider: string;
	voice?: string;
}

export interface WebRtcTransportEnv {
	fetchFn?: typeof fetch;
	getUserMedia?: (constraints: MediaStreamConstraints) => Promise<MediaStream>;
	createPeerConnection?: () => RTCPeerConnection;
	createAudioElement?: () => HTMLAudioElement;
	createAudioContext?: (opts?: AudioContextOptions) => AudioContext;
	now?: () => number;
}

export interface WebRtcVoiceTransportOptions {
	apiBase?: string;
	getToken?: () => string | null;
	refreshToken?: (staleToken: string | null) => Promise<string | null>;
	getInputDeviceId?: () => string | undefined;
	getOutputDeviceId?: () => string | undefined;
	getMuted?: () => boolean;
	onInputLevel?: (level: number) => void;
	onFallbackActivated?: () => Promise<void> | void;
	createFallbackTransport?: () => VoiceCallTransport;
	env?: WebRtcTransportEnv;
	dataChannelTimeoutMs?: number;
	disconnectGraceMs?: number;
	confirmTimeoutMs?: number;
}

const DEFAULT_API_BASE = 'https://api.tmgr.dev';
const DEFAULT_DC_TIMEOUT_MS = 10_000;
const DEFAULT_SDP_TIMEOUT_MS = 15_000;
const DEFAULT_DISCONNECT_GRACE_MS = 5_000;
const DEFAULT_CONFIRM_TIMEOUT_MS = 45_000;
const SERVER_TOOLS = new Set(['create_task', 'create_promise']);
const MUTATING_CLIENT_TOOLS = new Set(['spawn_session']);
const ENTER_KEYS = new Set(['enter', 'return', 'kp_enter', '\n', '\r']);

interface PendingConfirmEntry {
	callId: string;
	name: string;
	args: Record<string, unknown>;
	timer: ReturnType<typeof setTimeout>;
}

function buildBackendUrl(apiBase: string, path: string): string {
	const trimmed = apiBase.replace(/\/+$/, '');
	if (trimmed.endsWith('/api') && path.startsWith('/api/')) {
		return `${trimmed}${path.slice(4)}`;
	}
	return `${trimmed}${path}`;
}

function escapeXml(raw: string): string {
	return raw
		.replace(/&/g, '&amp;')
		.replace(/</g, '&lt;')
		.replace(/>/g, '&gt;')
		.replace(/"/g, '&quot;')
		.replace(/'/g, '&apos;');
}

function isSafeWebRtcUrl(rawUrl: string, apiBase: string): boolean {
	try {
		const parsed = new URL(rawUrl);
		const isLocal =
			parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1';
		if (
			parsed.protocol !== 'https:' &&
			!(parsed.protocol === 'http:' && isLocal)
		) {
			return false;
		}
		if (
			parsed.pathname !== '/v1/realtime/calls' &&
			parsed.pathname !== '/v1/realtime'
		) {
			return false;
		}
		if (parsed.origin === 'https://api.openai.com' || isLocal) {
			return true;
		}
		try {
			const backendOrigin = new URL(apiBase).origin;
			if (parsed.origin === backendOrigin) {
				return true;
			}
		} catch {
			// Ignore invalid apiBase URL.
		}
		return false;
	} catch {
		return false;
	}
}

function isDestructiveFlag(args: Record<string, unknown>): boolean {
	const d = args.destructive;
	return (
		d === true || (typeof d === 'string' && d.trim().toLowerCase() === 'true')
	);
}

function requiresConfirmation(
	toolName: string,
	args: Record<string, unknown>,
): boolean {
	if (MUTATING_CLIENT_TOOLS.has(toolName)) return true;
	if (isDestructiveFlag(args)) return true;
	if (toolName === 'screen_action') {
		const action =
			typeof args.action === 'string' ? args.action.trim().toLowerCase() : '';
		if (action === 'open_app' || action === 'type') return true;
		if (action === 'key') {
			const key =
				typeof args.key === 'string' ? args.key.trim().toLowerCase() : '';
			const hasModifiers =
				(Array.isArray(args.modifiers) && args.modifiers.length > 0) ||
				(typeof args.modifiers === 'string' &&
					args.modifiers.trim().length > 0);
			if (ENTER_KEYS.has(key) || key.includes('+') || hasModifiers) {
				return true;
			}
		}
	}
	return false;
}

function buildConfirmSummary(
	tool: string,
	args: Record<string, unknown>,
): string {
	const str = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');
	if (tool === 'spawn_session') {
		const ws = str(args.workspace);
		const harness = str(args.harness) || 'session';
		const prompt = str(args.prompt).slice(0, 140);
		return (
			`Confirm spawning ${harness}` +
			(ws ? ` in ${ws}` : '') +
			(prompt ? `: ${prompt}` : '')
		);
	}
	if (tool === 'send_to_session') {
		const sid = str(args.session_id);
		const msg = str(args.message).slice(0, 140);
		return (
			`Confirm sending to session` +
			(sid ? ` ${sid}` : '') +
			(msg ? `: ${msg}` : '')
		);
	}
	if (tool === 'screen_action') {
		const action = str(args.action) || 'action';
		const detail =
			str(args.app_name) || str(args.text) || str(args.key) || str(args.label);
		return detail
			? `Confirm screen ${action}: ${detail.slice(0, 120)}`
			: `Confirm screen ${action}`;
	}
	return `Confirm ${tool}`;
}

function buildClientToolTitle(
	tool: string,
	args: Record<string, unknown>,
): string {
	const str = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');
	if (tool === 'spawn_session') {
		const label = str(args.name) || str(args.workspace) || 'session';
		return `Spawn ${label}`;
	}
	if (tool === 'send_to_session') {
		const target = str(args.name) || str(args.session_id) || 'session';
		return `Send to ${target}`;
	}
	if (tool === 'screen_action') {
		const action = str(args.action) || 'action';
		return `Screen ${action}`;
	}
	if (tool === 'screen_highlight') {
		return str(args.label)
			? `Highlight ${str(args.label)}`
			: 'Highlight screen';
	}
	return tool.replace(/_/g, ' ');
}

function formatScreenContext(msg: {
	mode: string;
	revision: number;
	app_name: string;
	window_title: string;
	width: number;
	height: number;
	ax_elements: AxElement[];
}): string {
	const lines: string[] = [
		'<screen_context>',
		`mode=${escapeXml(msg.mode)} revision=${msg.revision} size=${msg.width}x${msg.height}`,
	];
	if (msg.app_name) lines.push(`app=${escapeXml(msg.app_name)}`);
	if (msg.window_title) lines.push(`window=${escapeXml(msg.window_title)}`);
	if (msg.ax_elements?.length) {
		lines.push('elements:');
		for (const el of msg.ax_elements.slice(0, 40)) {
			lines.push(
				`- element_id=${escapeXml(el.id)} role=${escapeXml(el.role)} label=${JSON.stringify(escapeXml(el.label))} rect=${el.x},${el.y},${el.w},${el.h}`,
			);
		}
	}
	lines.push('</screen_context>');
	return lines.join('\n');
}

function safeJsonParse(raw: string): Record<string, unknown> {
	if (!raw || !raw.trim()) return {};
	try {
		const parsed = JSON.parse(raw);
		return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
			? (parsed as Record<string, unknown>)
			: {};
	} catch {
		return {};
	}
}

export function createWebRtcVoiceTransport(
	options: WebRtcVoiceTransportOptions = {},
): VoiceCallTransport {
	const apiBase = options.apiBase || DEFAULT_API_BASE;
	const env = options.env ?? {};
	const fetchFn = env.fetchFn ?? ((...a) => fetch(...a));
	const nowFn = env.now ?? (() => Date.now());
	const dcTimeoutMs = options.dataChannelTimeoutMs ?? DEFAULT_DC_TIMEOUT_MS;
	const disconnectGraceMs =
		options.disconnectGraceMs ?? DEFAULT_DISCONNECT_GRACE_MS;
	const confirmTimeoutMs =
		options.confirmTimeoutMs ?? DEFAULT_CONFIRM_TIMEOUT_MS;

	let handlers: VoiceTransportHandlers | null = null;
	let fallback: VoiceCallTransport | null = null;
	let usingFallback = false;
	let closed = false;
	let sessionGen = 0;

	let pc: RTCPeerConnection | null = null;
	let dc: RTCDataChannel | null = null;
	let localStream: MediaStream | null = null;
	let audioEl: HTMLAudioElement | null = null;
	let activeAbort: AbortController | null = null;
	let levelCtx: AudioContext | null = null;
	let levelSource: MediaStreamAudioSourceNode | null = null;
	let levelAnalyser: AnalyserNode | null = null;
	let levelTimer: ReturnType<typeof setInterval> | null = null;

	let callId = '';
	let workspaceId: number | undefined;
	let isBriefing = false;
	let openingTurnSent = false;
	let startedAtMs = 0;
	let readyEmitted = false;
	let muted = false;
	let latestToken: string | null = null;
	const transcript: Array<{ role: string; text: string; item_id?: string }> =
		[];
	const actions: VoiceActionCard[] = [];
	const pendingConfirms = new Map<string, PendingConfirmEntry>();
	const activeClientTools = new Map<
		string,
		{ name: string; args: Record<string, unknown> }
	>();
	let dcOpenTimer: ReturnType<typeof setTimeout> | null = null;
	let disconnectTimer: ReturnType<typeof setTimeout> | null = null;
	let settleDcOpen: ((err?: Error) => void) | null = null;

	const upsertActionCard = (card: VoiceActionCard, gen?: number): void => {
		const idx = actions.findIndex((a) => a.action_id === card.action_id);
		if (idx >= 0) {
			actions.splice(idx, 1, card);
		} else {
			actions.push(card);
		}
		emitToClient({ type: 'action.card', ...card }, gen);
	};

	const stopLevelMonitor = (): void => {
		if (levelTimer) {
			clearInterval(levelTimer);
			levelTimer = null;
		}
		if (levelSource) {
			try {
				levelSource.disconnect();
			} catch {
				// Ignore teardown errors.
			}
			levelSource = null;
		}
		if (levelAnalyser) {
			try {
				levelAnalyser.disconnect();
			} catch {
				// Ignore teardown errors.
			}
			levelAnalyser = null;
		}
		if (levelCtx) {
			const ctx = levelCtx;
			levelCtx = null;
			try {
				if (ctx.state !== 'closed') {
					void ctx.close().catch(() => undefined);
				}
			} catch {
				// Ignore close errors.
			}
		}
		options.onInputLevel?.(0);
	};

	const startLevelMonitor = (stream: MediaStream, gen: number): void => {
		stopLevelMonitor();
		if (!options.onInputLevel) return;
		const createCtx =
			env.createAudioContext ??
			(typeof window !== 'undefined'
				? (opts?: AudioContextOptions) => {
						const Ctor =
							window.AudioContext ||
							(
								window as unknown as {
									webkitAudioContext?: typeof AudioContext;
								}
							).webkitAudioContext;
						return Ctor ? new Ctor(opts) : null;
					}
				: null);
		if (!createCtx) return;
		try {
			const ctx = createCtx();
			if (
				!ctx ||
				typeof ctx.createMediaStreamSource !== 'function' ||
				typeof ctx.createAnalyser !== 'function'
			) {
				return;
			}
			const source = ctx.createMediaStreamSource(stream);
			const analyser = ctx.createAnalyser();
			analyser.fftSize = 256;
			source.connect(analyser);
			levelCtx = ctx;
			levelSource = source;
			levelAnalyser = analyser;
			const buf = new Float32Array(analyser.fftSize);
			levelTimer = setInterval(() => {
				if (!isGenActive(gen) || !levelAnalyser) return;
				const curMuted = options.getMuted ? options.getMuted() : muted;
				if (curMuted) {
					options.onInputLevel?.(0);
					return;
				}
				if (typeof levelAnalyser.getFloatTimeDomainData === 'function') {
					levelAnalyser.getFloatTimeDomainData(buf);
					let sum = 0;
					for (let i = 0; i < buf.length; i++) {
						sum += buf[i] * buf[i];
					}
					options.onInputLevel?.(Math.sqrt(sum / buf.length));
				}
			}, 60);
		} catch {
			stopLevelMonitor();
		}
	};

	const isGenActive = (gen: number): boolean =>
		!closed && !usingFallback && gen === sessionGen;

	const emitToClient = (msg: ServerWireMessage, gen?: number): void => {
		if (closed || usingFallback || !handlers) return;
		if (gen !== undefined && gen !== sessionGen) return;
		handlers.onMessage(JSON.stringify(msg));
	};

	const readStoredToken = (): string | null => {
		if (options.getToken) return options.getToken();
		try {
			return (
				parseStoredToken(localStorage.getItem(TOKEN_STORAGE_KEY))?.token ?? null
			);
		} catch {
			return null;
		}
	};

	const refreshVoiceAuthToken = async (
		staleToken: string | null,
		forceRefresh: boolean,
	): Promise<string | null> => {
		const fresh = options.refreshToken
			? await options.refreshToken(staleToken)
			: await refreshStoredVoiceToken(apiBase, staleToken, { forceRefresh });
		if (fresh) {
			latestToken = fresh;
		}
		return fresh;
	};

	const authedPostJson = async (
		path: string,
		body: Record<string, unknown>,
		signal?: AbortSignal,
	): Promise<Response> => {
		const url = buildBackendUrl(apiBase, path);
		let didRefresh = false;
		let token =
			latestToken && !isTokenNearExpiry(latestToken, nowFn())
				? latestToken
				: readStoredToken();
		if (!token || isTokenNearExpiry(token, nowFn())) {
			didRefresh = true;
			const fresh = await refreshVoiceAuthToken(token, false);
			if (fresh) {
				token = fresh;
			}
		} else {
			latestToken = token;
		}

		const doPost = (t: string | null) =>
			fetchFn(url, {
				method: 'POST',
				headers: {
					'Content-Type': 'application/json',
					'X-Tmgr-Client': 'desktop-app',
					...(t ? { Authorization: `Bearer ${t}` } : {}),
				},
				body: JSON.stringify(body),
				...(signal ? { signal } : {}),
			});

		let res = await doPost(token);
		if (res.status === 401 && !didRefresh && !closed && !signal?.aborted) {
			const fresh = await refreshVoiceAuthToken(token, true);
			if (fresh && fresh !== token) {
				res = await doPost(fresh);
			}
		}
		return res;
	};

	const sendOaiEvent = (event: Record<string, unknown>): boolean => {
		if (!dc || dc.readyState !== 'open') return false;
		try {
			dc.send(JSON.stringify(event));
			return true;
		} catch {
			return false;
		}
	};

	const sendToolOutputToOpenAi = (callIdArg: string, output: unknown): void => {
		const serialized =
			typeof output === 'string' ? output : JSON.stringify(output);
		sendOaiEvent({
			type: 'conversation.item.create',
			item: {
				type: 'function_call_output',
				call_id: callIdArg,
				output: serialized,
			},
		});
		sendOaiEvent({ type: 'response.create' });
	};

	const clearDisconnectTimer = (): void => {
		if (disconnectTimer) {
			clearTimeout(disconnectTimer);
			disconnectTimer = null;
		}
	};

	const cleanupWebRtc = (): void => {
		if (dcOpenTimer) {
			clearTimeout(dcOpenTimer);
			dcOpenTimer = null;
		}
		clearDisconnectTimer();
		if (settleDcOpen) {
			const settle = settleDcOpen;
			settleDcOpen = null;
			settle(new Error('WebRTC transport closed'));
		}
		if (activeAbort) {
			try {
				activeAbort.abort();
			} catch {
				// Ignore abort errors.
			}
			activeAbort = null;
		}
		for (const entry of pendingConfirms.values()) {
			clearTimeout(entry.timer);
		}
		pendingConfirms.clear();
		activeClientTools.clear();
		stopLevelMonitor();

		if (dc) {
			try {
				dc.onopen = null;
				dc.onmessage = null;
				dc.onclose = null;
				dc.onerror = null;
				if (dc.readyState === 'open' || dc.readyState === 'connecting') {
					dc.close();
				}
			} catch {
				// Best-effort close.
			}
			dc = null;
		}

		if (pc) {
			try {
				pc.ontrack = null;
				pc.onconnectionstatechange = null;
				pc.oniceconnectionstatechange = null;
				pc.close();
			} catch {
				// Best-effort close.
			}
			pc = null;
		}

		if (localStream) {
			for (const track of localStream.getTracks()) {
				try {
					track.stop();
				} catch {
					// Best-effort stop.
				}
			}
			localStream = null;
		}

		if (audioEl) {
			try {
				audioEl.pause?.();
				audioEl.srcObject = null;
				audioEl.remove?.();
			} catch {
				// Best-effort cleanup.
			}
			audioEl = null;
		}
	};

	const activateFallback = async (
		callStartRaw: string,
		gen: number,
	): Promise<void> => {
		cleanupWebRtc();
		if (closed || gen !== sessionGen || !handlers) return;
		const createFb =
			options.createFallbackTransport ??
			(() =>
				createTauriVoiceTransport({
					apiBase,
					getToken: () => {
						if (latestToken && !isTokenNearExpiry(latestToken, nowFn())) {
							return latestToken;
						}
						return readStoredToken();
					},
					refreshToken: (stale) => refreshVoiceAuthToken(stale, true),
				}));
		const fb = createFb();
		try {
			await fb.connect(handlers);
		} catch (err) {
			await fb.close().catch(() => undefined);
			throw err;
		}
		if (closed || gen !== sessionGen) {
			await fb.close().catch(() => undefined);
			return;
		}
		fallback = fb;
		usingFallback = true;
		await options.onFallbackActivated?.();
		await fb.send(callStartRaw);
	};

	const executeServerTool = async (
		toolCallId: string,
		name: string,
		args: Record<string, unknown>,
		gen: number,
		signal?: AbortSignal,
	): Promise<void> => {
		try {
			const res = await authedPostJson(
				'/api/voice-call/tool-exec',
				{
					name,
					args,
					...(workspaceId !== undefined ? { workspace_id: workspaceId } : {}),
					call_id: toolCallId,
				},
				signal,
			);
			if (!isGenActive(gen)) return;
			if (!res.ok) {
				sendToolOutputToOpenAi(toolCallId, {
					ok: false,
					error: `Server tool failed (HTTP ${res.status})`,
				});
				return;
			}
			const json = (await res.json()) as {
				data?: { result?: unknown; action_card?: VoiceActionCard };
			};
			if (!isGenActive(gen)) return;
			if (json?.data?.action_card) {
				actions.push(json.data.action_card);
				emitToClient({ type: 'action.card', ...json.data.action_card }, gen);
			}
			sendToolOutputToOpenAi(toolCallId, json?.data?.result ?? { ok: true });
		} catch (err) {
			if (!isGenActive(gen)) return;
			sendToolOutputToOpenAi(toolCallId, {
				ok: false,
				error: err instanceof Error ? err.message : String(err),
			});
		}
	};

	const handleOaiEvent = (raw: string, gen: number): void => {
		if (!isGenActive(gen)) return;
		let event: Record<string, unknown>;
		try {
			const parsed = JSON.parse(raw);
			if (!parsed || typeof parsed !== 'object') return;
			event = parsed as Record<string, unknown>;
		} catch {
			return;
		}

		const type = typeof event.type === 'string' ? event.type : '';
		if (!type) return;

		switch (type) {
			case 'session.created':
			case 'session.updated':
				if (!readyEmitted) {
					readyEmitted = true;
					startedAtMs = nowFn();
					emitToClient(
						{
							type: 'call.ready',
							call_id: callId,
							provider: 'openai',
							sample_rate: 24_000,
							server_time_ms: startedAtMs,
						},
						gen,
					);
					if (isBriefing && !openingTurnSent) {
						openingTurnSent = true;
						sendOaiEvent({ type: 'response.create' });
					}
				}
				break;

			case 'input_audio_buffer.speech_started':
				emitToClient({ type: 'audio.clear' }, gen);
				emitToClient({ type: 'state', state: 'listening' }, gen);
				break;

			case 'input_audio_buffer.speech_stopped':
				emitToClient({ type: 'state', state: 'thinking' }, gen);
				break;

			case 'conversation.item.input_audio_transcription.completed': {
				const text =
					typeof event.transcript === 'string' ? event.transcript.trim() : '';
				const itemId =
					typeof event.item_id === 'string' ? event.item_id : `u_${nowFn()}`;
				if (text) {
					transcript.push({ role: 'user', text, item_id: itemId });
					emitToClient(
						{
							type: 'transcript.delta',
							role: 'user',
							item_id: itemId,
							text,
							final: true,
						},
						gen,
					);
				}
				break;
			}

			case 'output_audio_buffer.started':
			case 'response.output_audio.delta':
			case 'response.audio.delta':
				emitToClient({ type: 'state', state: 'speaking' }, gen);
				break;

			case 'response.output_audio_transcript.delta':
			case 'response.audio_transcript.delta': {
				const delta = typeof event.delta === 'string' ? event.delta : '';
				const itemId =
					typeof event.item_id === 'string' ? event.item_id : `a_${nowFn()}`;
				if (delta) {
					emitToClient(
						{
							type: 'transcript.delta',
							role: 'assistant',
							item_id: itemId,
							text: delta,
							final: false,
						},
						gen,
					);
				}
				break;
			}

			case 'response.output_audio_transcript.done':
			case 'response.audio_transcript.done': {
				const text =
					typeof event.transcript === 'string' ? event.transcript.trim() : '';
				const itemId =
					typeof event.item_id === 'string' ? event.item_id : `a_${nowFn()}`;
				if (text) {
					transcript.push({ role: 'assistant', text, item_id: itemId });
					emitToClient(
						{
							type: 'transcript.delta',
							role: 'assistant',
							item_id: itemId,
							text,
							final: true,
						},
						gen,
					);
				}
				break;
			}

			case 'response.function_call_arguments.done': {
				const fnCallId = typeof event.call_id === 'string' ? event.call_id : '';
				const name = typeof event.name === 'string' ? event.name : '';
				const argsRaw =
					typeof event.arguments === 'string' ? event.arguments : '{}';
				if (!fnCallId || !name) break;
				const args = safeJsonParse(argsRaw);
				emitToClient({ type: 'state', state: 'tool_call' }, gen);

				if (SERVER_TOOLS.has(name)) {
					void executeServerTool(
						fnCallId,
						name,
						args,
						gen,
						activeAbort?.signal,
					);
				} else if (requiresConfirmation(name, args)) {
					const confirmId = `cfm_${Math.random().toString(36).slice(2, 10)}`;
					const summary = buildConfirmSummary(name, args);
					const timer = setTimeout(() => {
						const cur = pendingConfirms.get(confirmId);
						if (!cur) return;
						pendingConfirms.delete(confirmId);
						if (!isGenActive(gen)) return;
						upsertActionCard(
							{
								action_id: confirmId,
								tool: name,
								status: 'denied',
								title: buildClientToolTitle(name, args),
								detail: 'Confirmation timed out',
							},
							gen,
						);
						sendToolOutputToOpenAi(fnCallId, {
							ok: false,
							error: 'confirmation_timeout',
						});
					}, confirmTimeoutMs);
					pendingConfirms.set(confirmId, {
						callId: fnCallId,
						name,
						args,
						timer,
					});
					upsertActionCard(
						{
							action_id: `act_${fnCallId}`,
							tool: name,
							status: 'pending_confirm',
							title: buildClientToolTitle(name, args),
							detail: summary,
						},
						gen,
					);
					emitToClient(
						{
							type: 'confirm.request',
							confirm_id: confirmId,
							tool: name,
							summary,
							args,
						},
						gen,
					);
				} else {
					activeClientTools.set(fnCallId, { name, args });
					upsertActionCard(
						{
							action_id: `act_${fnCallId}`,
							tool: name,
							status: 'running',
							title: buildClientToolTitle(name, args),
						},
						gen,
					);
					emitToClient(
						{
							type: 'tool.request',
							tool_call_id: fnCallId,
							name,
							args,
						},
						gen,
					);
				}
				break;
			}

			case 'output_audio_buffer.stopped':
			case 'response.done':
				emitToClient({ type: 'state', state: 'listening' }, gen);
				break;

			case 'error': {
				const errObj = (
					event.error && typeof event.error === 'object' ? event.error : {}
				) as Record<string, unknown>;
				const code =
					typeof errObj.code === 'string' ? errObj.code : 'provider_error';
				if (code === 'response_cancel_not_active') break;
				const message =
					typeof errObj.message === 'string'
						? errObj.message
						: 'OpenAI Realtime error';
				emitToClient({ type: 'error', code, message }, gen);
				break;
			}
		}
	};

	const startWebRtcSession = async (
		msg: Extract<ClientWireMessage, { type: 'call.start' }>,
		rawStart: string,
	): Promise<void> => {
		const gen = ++sessionGen;
		cleanupWebRtc();
		callId = msg.call_id;
		workspaceId = msg.workspace_id;
		isBriefing = msg.context?.room_kind === 'briefing';
		openingTurnSent = false;
		readyEmitted = false;
		startedAtMs = 0;
		transcript.length = 0;
		actions.length = 0;

		const abort = new AbortController();
		activeAbort = abort;

		const hasRtc =
			Boolean(env.createPeerConnection) ||
			typeof RTCPeerConnection !== 'undefined';
		const hasMedia =
			Boolean(env.getUserMedia) ||
			(typeof navigator !== 'undefined' &&
				Boolean(navigator.mediaDevices?.getUserMedia));
		if (!hasRtc || !hasMedia) {
			await activateFallback(rawStart, gen);
			return;
		}

		let session: EphemeralWebRtcSession | null = null;
		try {
			const res = await authedPostJson(
				'/api/voice-call/webrtc-session',
				{
					...(msg.workspace_id !== undefined
						? { workspace_id: msg.workspace_id }
						: {}),
					...(msg.room_id ? { room_id: msg.room_id } : {}),
					...(msg.machine ? { machine: msg.machine } : {}),
					...(msg.language ? { language: msg.language } : {}),
					...(msg.voice ? { voice: msg.voice } : {}),
					...(msg.context
						? { context: msg.context satisfies VoiceCallContext }
						: {}),
				},
				abort.signal,
			);
			if (!isGenActive(gen)) return;
			if (res.ok) {
				const json = (await res.json()) as {
					data?: Partial<EphemeralWebRtcSession>;
				};
				if (!isGenActive(gen)) return;
				const data = json?.data;
				if (
					data &&
					typeof data.client_secret === 'string' &&
					data.client_secret.trim() &&
					typeof data.webrtc_url === 'string' &&
					isSafeWebRtcUrl(data.webrtc_url.trim(), apiBase)
				) {
					session = {
						client_secret: data.client_secret.trim(),
						expires_at:
							typeof data.expires_at === 'number' ? data.expires_at : 0,
						model: typeof data.model === 'string' ? data.model : '',
						webrtc_url: data.webrtc_url.trim(),
						provider:
							typeof data.provider === 'string' ? data.provider : 'openai',
						voice: typeof data.voice === 'string' ? data.voice : undefined,
					};
				}
			}
		} catch {
			session = null;
		}
		if (!isGenActive(gen)) return;
		if (!session) {
			await activateFallback(rawStart, gen);
			return;
		}

		let webrtcSetupFailed = false;
		try {
			const inputDeviceId = options.getInputDeviceId?.();
			const audioConstraints: MediaTrackConstraints = {
				echoCancellation: true,
				noiseSuppression: true,
				autoGainControl: true,
				...(inputDeviceId ? { deviceId: { ideal: inputDeviceId } } : {}),
			};
			const getUserMedia =
				env.getUserMedia ?? ((c) => navigator.mediaDevices.getUserMedia(c));
			const acquiredStream = await getUserMedia({ audio: audioConstraints });
			if (!isGenActive(gen)) {
				for (const t of acquiredStream.getTracks()) {
					try {
						t.stop();
					} catch {
						// Ignore stop errors.
					}
				}
				return;
			}
			localStream = acquiredStream;
			const isMuted = options.getMuted ? options.getMuted() : muted;
			muted = isMuted;
			for (const track of localStream.getAudioTracks()) {
				track.enabled = !isMuted;
			}
			startLevelMonitor(localStream, gen);

			pc = env.createPeerConnection
				? env.createPeerConnection()
				: new RTCPeerConnection();

			for (const track of localStream.getAudioTracks()) {
				pc.addTrack(track, localStream);
			}

			audioEl = env.createAudioElement
				? env.createAudioElement()
				: document.createElement('audio');
			audioEl.autoplay = true;
			const outputDeviceId = options.getOutputDeviceId?.();
			const sinkAudio = audioEl as HTMLAudioElement & {
				setSinkId?: (id: string) => Promise<void>;
			};
			if (outputDeviceId && typeof sinkAudio.setSinkId === 'function') {
				void sinkAudio.setSinkId(outputDeviceId).catch(() => undefined);
			}

			pc.ontrack = (e) => {
				if (!isGenActive(gen) || !audioEl) return;
				if (e.streams && e.streams[0]) {
					audioEl.srcObject = e.streams[0];
				} else if (e.track && typeof MediaStream !== 'undefined') {
					audioEl.srcObject = new MediaStream([e.track]);
				}
				void audioEl.play?.()?.catch(() => undefined);
			};

			let dcOpenedFlag = false;
			dc = pc.createDataChannel('oai-events');
			const dcOpened = new Promise<void>((resolve, reject) => {
				let settled = false;
				const finish = (err?: Error) => {
					if (settled) return;
					settled = true;
					if (settleDcOpen === finish) {
						settleDcOpen = null;
					}
					if (dcOpenTimer) {
						clearTimeout(dcOpenTimer);
						dcOpenTimer = null;
					}
					if (err) reject(err);
					else resolve();
				};
				settleDcOpen = finish;

				if (!dc) {
					finish(new Error('DataChannel unavailable'));
					return;
				}
				dc.onopen = () => {
					dcOpenedFlag = true;
					if (isGenActive(gen) && !readyEmitted) {
						readyEmitted = true;
						startedAtMs = nowFn();
						emitToClient(
							{
								type: 'call.ready',
								call_id: callId,
								provider: 'openai',
								sample_rate: 24_000,
								server_time_ms: startedAtMs,
							},
							gen,
						);
						if (isBriefing && !openingTurnSent) {
							openingTurnSent = true;
							sendOaiEvent({ type: 'response.create' });
						}
					}
					finish();
				};
				dc.onerror = () => {
					if (!readyEmitted) {
						finish(new Error('WebRTC data channel error'));
					} else if (isGenActive(gen)) {
						cleanupWebRtc();
						handlers?.onClose({ error: 'WebRTC data channel error' });
					}
				};
			});
			// Prevent unhandled rejection if cleanupWebRtc() settles dcOpened before await dcOpened.
			dcOpened.catch(() => undefined);

			dc.onmessage = (e) => {
				if (typeof e.data === 'string') {
					handleOaiEvent(e.data, gen);
				}
			};

			dc.onclose = () => {
				if (!isGenActive(gen)) return;
				if (!readyEmitted) {
					settleDcOpen?.(new Error('WebRTC data channel closed before open'));
					return;
				}
				cleanupWebRtc();
				handlers?.onClose({ reason: 'WebRTC data channel closed' });
			};

			pc.onconnectionstatechange = () => {
				if (!pc || !isGenActive(gen)) return;
				const st = pc.connectionState;
				if (st === 'connected') {
					clearDisconnectTimer();
				} else if (st === 'failed' || st === 'closed') {
					if (!readyEmitted) {
						settleDcOpen?.(new Error(`WebRTC connection ${st} before ready`));
						return;
					}
					cleanupWebRtc();
					handlers?.onClose({ error: `WebRTC connection ${st}` });
				} else if (st === 'disconnected' && !disconnectTimer) {
					disconnectTimer = setTimeout(() => {
						disconnectTimer = null;
						if (
							pc &&
							isGenActive(gen) &&
							pc.connectionState === 'disconnected'
						) {
							if (!readyEmitted) {
								settleDcOpen?.(
									new Error('WebRTC connection disconnected before ready'),
								);
								return;
							}
							cleanupWebRtc();
							handlers?.onClose({ error: 'WebRTC connection disconnected' });
						}
					}, disconnectGraceMs);
				}
			};

			const offer = await pc.createOffer();
			if (!isGenActive(gen)) return;
			await pc.setLocalDescription(offer);
			if (!isGenActive(gen)) return;

			const sdpAbort = new AbortController();
			const onParentAbort = () => sdpAbort.abort();
			abort.signal.addEventListener('abort', onParentAbort, { once: true });
			const sdpTimer = setTimeout(
				() => sdpAbort.abort(),
				DEFAULT_SDP_TIMEOUT_MS,
			);
			const sdpUrl = session.webrtc_url;
			const sdpSecret = session.client_secret;
			session.client_secret = '';
			session = null;
			let sdpRes: Response;
			try {
				sdpRes = await fetchFn(sdpUrl, {
					method: 'POST',
					headers: {
						Authorization: `Bearer ${sdpSecret}`,
						'Content-Type': 'application/sdp',
					},
					body: offer.sdp ?? '',
					signal: sdpAbort.signal,
				});
			} finally {
				clearTimeout(sdpTimer);
				abort.signal.removeEventListener('abort', onParentAbort);
			}
			if (!isGenActive(gen)) return;
			if (!sdpRes.ok) {
				throw new Error(`OpenAI SDP exchange failed (HTTP ${sdpRes.status})`);
			}
			const answerSdp = await sdpRes.text();
			if (!isGenActive(gen) || !pc) return;
			await pc.setRemoteDescription({ type: 'answer', sdp: answerSdp });
			if (!isGenActive(gen)) return;

			if (!dcOpenedFlag && settleDcOpen) {
				const finishRef = settleDcOpen;
				dcOpenTimer = setTimeout(() => {
					dcOpenTimer = null;
					finishRef(new Error('WebRTC data channel open timeout'));
				}, dcTimeoutMs);
			}
			await dcOpened;
		} catch {
			webrtcSetupFailed = true;
		}
		if (webrtcSetupFailed) {
			if (!isGenActive(gen)) return;
			await activateFallback(rawStart, gen);
		}
	};

	return {
		async connect(h) {
			closed = false;
			usingFallback = false;
			fallback = null;
			handlers = h;
		},

		async send(raw) {
			if (closed) return;
			if (usingFallback && fallback) {
				await fallback.send(raw);
				return;
			}

			let msg: ClientWireMessage;
			try {
				msg = JSON.parse(raw) as ClientWireMessage;
			} catch {
				return;
			}

			switch (msg.type) {
				case 'call.start':
					await startWebRtcSession(msg, raw);
					break;

				case 'audio.append':
				case 'audio.commit':
					break;

				case 'mute':
					muted = msg.muted;
					if (localStream) {
						for (const track of localStream.getAudioTracks()) {
							track.enabled = !muted;
						}
					}
					break;

				case 'barge_in':
					sendOaiEvent({ type: 'response.cancel' });
					sendOaiEvent({ type: 'output_audio_buffer.clear' });
					break;

				case 'tool.result': {
					const toolMeta = activeClientTools.get(msg.tool_call_id);
					if (toolMeta) {
						activeClientTools.delete(msg.tool_call_id);
						const rec = (
							msg.data && typeof msg.data === 'object' ? msg.data : {}
						) as Record<string, unknown>;
						const sessionId =
							typeof rec.session_id === 'string' && rec.session_id.trim()
								? rec.session_id.trim()
								: typeof toolMeta.args.session_id === 'string' &&
									  toolMeta.args.session_id.trim()
									? toolMeta.args.session_id.trim()
									: '';
						upsertActionCard({
							action_id: `act_${msg.tool_call_id}`,
							tool: toolMeta.name,
							status: msg.ok ? 'done' : 'error',
							title: buildClientToolTitle(toolMeta.name, toolMeta.args),
							...(msg.error ? { detail: msg.error } : {}),
							...(sessionId ? { ref: { kind: 'session', id: sessionId } } : {}),
						});
					}
					const payload: Record<string, unknown> = { ok: msg.ok };
					if (msg.data !== undefined) payload.data = msg.data;
					if (msg.error) payload.error = msg.error;
					sendToolOutputToOpenAi(msg.tool_call_id, payload);
					break;
				}

				case 'confirm.response': {
					const entry = pendingConfirms.get(msg.confirm_id);
					if (!entry) break;
					clearTimeout(entry.timer);
					pendingConfirms.delete(msg.confirm_id);
					if (msg.approved) {
						activeClientTools.set(entry.callId, {
							name: entry.name,
							args: entry.args,
						});
						upsertActionCard({
							action_id: `act_${entry.callId}`,
							tool: entry.name,
							status: 'running',
							title: buildClientToolTitle(entry.name, entry.args),
						});
						emitToClient({
							type: 'tool.request',
							tool_call_id: entry.callId,
							name: entry.name,
							args: entry.args,
						});
					} else {
						upsertActionCard({
							action_id: `act_${entry.callId}`,
							tool: entry.name,
							status: 'denied',
							title: buildClientToolTitle(entry.name, entry.args),
							detail: 'User denied action',
						});
						sendToolOutputToOpenAi(entry.callId, {
							ok: false,
							denied: true,
							error: 'User denied action',
						});
					}
					break;
				}

				case 'session.event': {
					const text = [
						'<session_event_data>',
						`session_name=${escapeXml(msg.name)}`,
						`session_id=${escapeXml(msg.session_id)}`,
						`event=${escapeXml(msg.event)}`,
						`summary=${escapeXml(msg.summary)}`,
						'</session_event_data>',
					].join('\n');
					sendOaiEvent({
						type: 'conversation.item.create',
						item: {
							type: 'message',
							role: 'user',
							content: [{ type: 'input_text', text }],
						},
					});
					sendOaiEvent({ type: 'response.create' });
					break;
				}

				case 'context.update': {
					if (!Array.isArray(msg.messages) || msg.messages.length === 0) break;
					const lines = msg.messages
						.filter((m) => m && typeof m.text === 'string' && m.text.trim())
						.map(
							(m) => `- [${escapeXml(m.role)}]: ${escapeXml(m.text.trim())}`,
						);
					if (lines.length === 0) break;
					const openTag = msg.room_id
						? `<chat_context_update room_id="${escapeXml(msg.room_id)}">`
						: '<chat_context_update>';
					sendOaiEvent({
						type: 'conversation.item.create',
						item: {
							type: 'message',
							role: 'user',
							content: [
								{
									type: 'input_text',
									text: `${openTag}\n${lines.join('\n')}\n</chat_context_update>`,
								},
							],
						},
					});
					break;
				}

				case 'screen.mode': {
					sendOaiEvent({
						type: 'conversation.item.create',
						item: {
							type: 'message',
							role: 'user',
							content: [
								{
									type: 'input_text',
									text: `<screen_context>\nmode=${escapeXml(msg.mode)} revision=${msg.revision}\n</screen_context>`,
								},
							],
						},
					});
					break;
				}

				case 'screen.cancel': {
					sendOaiEvent({ type: 'response.cancel' });
					sendOaiEvent({ type: 'output_audio_buffer.clear' });
					sendOaiEvent({
						type: 'conversation.item.create',
						item: {
							type: 'message',
							role: 'user',
							content: [
								{
									type: 'input_text',
									text: `<screen_context>\ncancelled=true revision=${msg.revision} reason=${escapeXml(msg.reason)}\n</screen_context>`,
								},
							],
						},
					});
					break;
				}

				case 'screen.frame': {
					const dataUri = `data:${msg.mime || 'image/jpeg'};base64,${msg.data_b64}`;
					sendOaiEvent({
						type: 'conversation.item.create',
						item: {
							type: 'message',
							role: 'user',
							content: [
								{ type: 'input_image', image_url: dataUri },
								{ type: 'input_text', text: formatScreenContext(msg) },
							],
						},
					});
					break;
				}

				case 'call.hangup': {
					const durationSec = startedAtMs
						? Math.max(0, Math.floor((nowFn() - startedAtMs) / 1000))
						: 0;
					emitToClient({
						type: 'call.summary',
						call_id: callId,
						duration_sec: durationSec,
						transcript: [...transcript],
						actions: [...actions],
						summary_md: '',
					});
					sessionGen += 1;
					cleanupWebRtc();
					break;
				}
			}
		},

		isWebRtcActive() {
			return !closed && !usingFallback && pc !== null;
		},

		async setInputDevice(deviceId: string) {
			if (usingFallback && fallback?.setInputDevice) {
				await fallback.setInputDevice(deviceId);
				return;
			}
			if (closed || !pc) return;
			const gen = sessionGen;
			const getUserMedia =
				env.getUserMedia ?? ((c) => navigator.mediaDevices.getUserMedia(c));
			const constraints: MediaTrackConstraints = {
				echoCancellation: true,
				noiseSuppression: true,
				autoGainControl: true,
				...(deviceId ? { deviceId: { ideal: deviceId } } : {}),
			};
			const newStream = await getUserMedia({ audio: constraints });
			if (!isGenActive(gen) || !pc) {
				for (const t of newStream.getTracks()) {
					try {
						t.stop();
					} catch {
						// Ignore stop errors.
					}
				}
				return;
			}
			const isMuted = options.getMuted ? options.getMuted() : muted;
			muted = isMuted;
			const newTracks = newStream.getAudioTracks();
			for (const t of newTracks) {
				t.enabled = !isMuted;
			}
			const newTrack = newTracks[0] ?? null;
			const sender = pc
				.getSenders?.()
				.find((s) => s.track?.kind === 'audio' || (!s.track && newTrack));
			if (sender && typeof sender.replaceTrack === 'function') {
				try {
					await sender.replaceTrack(newTrack);
				} catch (err) {
					for (const t of newStream.getTracks()) {
						try {
							t.stop();
						} catch {
							// Ignore stop errors.
						}
					}
					throw err;
				}
			}
			if (!isGenActive(gen) || !pc) {
				for (const t of newStream.getTracks()) {
					try {
						t.stop();
					} catch {
						// Ignore stop errors.
					}
				}
				return;
			}
			const oldStream = localStream;
			localStream = newStream;
			if (oldStream) {
				for (const t of oldStream.getTracks()) {
					try {
						t.stop();
					} catch {
						// Ignore stop errors.
					}
				}
			}
			startLevelMonitor(newStream, gen);
		},

		async setOutputDevice(deviceId: string) {
			if (usingFallback && fallback?.setOutputDevice) {
				await fallback.setOutputDevice(deviceId);
				return;
			}
			if (!audioEl) return;
			const sinkAudio = audioEl as HTMLAudioElement & {
				setSinkId?: (id: string) => Promise<void>;
			};
			if (typeof sinkAudio.setSinkId === 'function') {
				await sinkAudio.setSinkId(deviceId).catch(() => undefined);
			}
		},

		async close() {
			closed = true;
			sessionGen += 1;
			handlers = null;
			cleanupWebRtc();
			if (fallback) {
				const fb = fallback;
				fallback = null;
				await fb.close().catch(() => undefined);
			}
		},
	};
}
