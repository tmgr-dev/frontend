import { withCrossTabLockFallback } from '@/utils/authRetry';
import { isDesktopApp } from '@/utils/desktop';
import type { TokenEnvelope } from '@/utils/tokenRefresher';
import { parseStoredToken, TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
	AxElement,
	ClientWireMessage,
	ScreenFrameTrigger,
	ScreenShareMode,
	ServerWireMessage,
	SessionEventKind,
	VoiceCallContext,
	VoiceCallPhase,
	VoiceCallSummary,
	VoiceContextUpdateMessage,
} from './types';

export interface VoiceTransportHandlers {
	onMessage: (raw: string) => void;
	onClose: (info: { code?: number; reason?: string; error?: string }) => void;
}

export interface VoiceCallTransport {
	connect(handlers: VoiceTransportHandlers): Promise<void>;
	send(raw: string): Promise<void>;
	close(): Promise<void>;
	setInputDevice?(deviceId: string): Promise<void>;
	setOutputDevice?(deviceId: string): Promise<void>;
	isWebRtcActive?(): boolean;
}

const TOKEN_EXPIRY_SKEW_MS = 60_000;

export function isTokenNearExpiry(
	token: string,
	nowMs = Date.now(),
	skewMs = TOKEN_EXPIRY_SKEW_MS,
): boolean {
	const parts = token.split('.');
	if (parts.length !== 3 || !parts[1]) {
		return false;
	}
	try {
		const b64 = parts[1].replace(/-/g, '+').replace(/_/g, '/');
		const padded = b64 + '='.repeat((4 - (b64.length % 4)) % 4);
		const payload = JSON.parse(atob(padded)) as { exp?: unknown };
		if (typeof payload?.exp !== 'number' || !Number.isFinite(payload.exp)) {
			return false;
		}
		return payload.exp * 1000 <= nowMs + skewMs;
	} catch {
		return false;
	}
}

function isVoiceCallUnauthorizedError(err: unknown): boolean {
	const msg =
		typeof err === 'string'
			? err
			: err instanceof Error
				? err.message
				: String(err ?? '');
	return /\bHTTP\s*401\b/i.test(msg);
}

function buildRefreshUrl(apiBase: string): string {
	const trimmed = apiBase.replace(/\/+$/, '');
	return trimmed.endsWith('/api')
		? `${trimmed}/auth/refresh`
		: `${trimmed}/api/auth/refresh`;
}

async function requestDesktopVoiceToken(
	forceRefresh: boolean,
	syncOnly = false,
): Promise<string | null> {
	if (!isDesktopApp()) return null;
	try {
		const tok = await invoke<string | null>('manager_voice_call_auth_token', {
			forceRefresh,
			...(syncOnly ? { syncOnly: true } : {}),
		});
		return typeof tok === 'string' && tok.trim() ? tok.trim() : null;
	} catch {
		return null;
	}
}

export async function refreshStoredVoiceToken(
	apiBase: string,
	staleToken: string | null,
	options?: { forceRefresh?: boolean },
): Promise<string | null> {
	const forceRefresh = options?.forceRefresh ?? false;
	const locks = typeof navigator !== 'undefined' ? navigator.locks : undefined;
	const localToken = await withCrossTabLockFallback(
		locks,
		'tmgr-token-refresh',
		async () => {
			let stored: TokenEnvelope | null = null;
			try {
				stored = parseStoredToken(localStorage.getItem(TOKEN_STORAGE_KEY));
			} catch {
				return null;
			}
			if (!stored) {
				return null;
			}
			if (
				stored.token &&
				staleToken &&
				stored.token !== staleToken &&
				!isTokenNearExpiry(stored.token)
			) {
				return stored.token;
			}
			if (!stored.refresh_token) {
				return null;
			}
			const usedRefreshToken = stored.refresh_token;
			try {
				const res = await fetch(buildRefreshUrl(apiBase), {
					method: 'POST',
					headers: {
						'Content-Type': 'application/json',
						'X-Tmgr-Client': 'desktop-app',
					},
					body: JSON.stringify({ refresh_token: usedRefreshToken }),
				});
				if (!res.ok) {
					return null;
				}
				const json = (await res.json()) as {
					data?: TokenEnvelope;
				} & Partial<TokenEnvelope>;
				const envelope = json?.data ?? json;
				if (
					!envelope ||
					typeof envelope.token !== 'string' ||
					!envelope.token
				) {
					return null;
				}
				const nextEnvelope: TokenEnvelope = {
					...stored,
					...envelope,
					token: envelope.token,
					refresh_token:
						typeof envelope.refresh_token === 'string' && envelope.refresh_token
							? envelope.refresh_token
							: usedRefreshToken,
				};
				try {
					const latest = parseStoredToken(
						localStorage.getItem(TOKEN_STORAGE_KEY),
					);
					if (!latest) {
						return null;
					}
					if (
						latest.refresh_token &&
						latest.refresh_token !== usedRefreshToken
					) {
						return latest.token;
					}
					localStorage.setItem(TOKEN_STORAGE_KEY, JSON.stringify(nextEnvelope));
				} catch {
					// Still return the refreshed token even if storage write fails.
				}
				return nextEnvelope.token;
			} catch {
				return null;
			}
		},
	);

	if (localToken) {
		if (isDesktopApp()) {
			await requestDesktopVoiceToken(false, true);
		}
		return localToken;
	}

	if (!isDesktopApp()) {
		return null;
	}

	if (!forceRefresh) {
		const cached = await requestDesktopVoiceToken(false);
		if (cached && cached !== staleToken && !isTokenNearExpiry(cached)) {
			return cached;
		}
	}

	const bridged = await requestDesktopVoiceToken(true);
	if (
		bridged &&
		bridged !== staleToken &&
		(forceRefresh || !isTokenNearExpiry(bridged))
	) {
		return bridged;
	}
	return null;
}

export function createTauriVoiceTransport(options?: {
	apiBase?: string;
	getToken?: () => string | null;
	refreshToken?: (staleToken: string | null) => Promise<string | null>;
}): VoiceCallTransport {
	let connId: string | null = null;
	let unlistenMsg: UnlistenFn | null = null;
	let unlistenClose: UnlistenFn | null = null;
	let closed = false;

	const cleanupListeners = () => {
		unlistenMsg?.();
		unlistenMsg = null;
		unlistenClose?.();
		unlistenClose = null;
	};

	const readStoredToken = (): string | null => {
		if (options?.getToken) return options.getToken();
		try {
			return (
				parseStoredToken(localStorage.getItem(TOKEN_STORAGE_KEY))?.token ?? null
			);
		} catch {
			return null;
		}
	};

	return {
		async connect(handlers) {
			cleanupListeners();
			closed = false;
			const buffered: Array<{ conn_id: string; payload: string }> = [];
			let readyId: string | null = null;

			unlistenMsg = await listen<{ conn_id: string; payload: string }>(
				'manager://voice-call-message',
				(event) => {
					if (closed) return;
					if (!readyId) {
						buffered.push(event.payload);
						return;
					}
					if (event.payload.conn_id === readyId) {
						handlers.onMessage(event.payload.payload);
					}
				},
			);

			unlistenClose = await listen<{
				conn_id: string;
				code?: number | null;
				reason?: string | null;
				error?: string | null;
			}>('manager://voice-call-close', (event) => {
				if (readyId && event.payload.conn_id === readyId) {
					connId = null;
					cleanupListeners();
					handlers.onClose({
						code: event.payload.code ?? undefined,
						reason: event.payload.reason ?? undefined,
						error: event.payload.error ?? undefined,
					});
				}
			});

			try {
				const apiBase = options?.apiBase || 'https://api.tmgr.dev';
				let token = readStoredToken();
				let refreshed = false;

				const tryRefresh = async (
					staleToken: string | null,
					forceRefresh: boolean,
				): Promise<string | null> => {
					if (refreshed) return null;
					const next = options?.refreshToken
						? await options.refreshToken(staleToken)
						: await refreshStoredVoiceToken(apiBase, staleToken, {
								forceRefresh,
							});
					if (next) {
						refreshed = true;
					}
					return next;
				};

				if (!token || isTokenNearExpiry(token)) {
					const fresh = await tryRefresh(token, false);
					if (closed) {
						cleanupListeners();
						return;
					}
					if (fresh) {
						token = fresh;
					}
				}

				let id: string;
				try {
					id = await invoke<string>('manager_voice_call_connect', {
						apiBase,
						token,
					});
				} catch (err) {
					if (closed || refreshed || !isVoiceCallUnauthorizedError(err)) {
						throw err;
					}
					const fresh = await tryRefresh(token, true);
					if (closed) {
						cleanupListeners();
						return;
					}
					if (!fresh) {
						throw err;
					}
					id = await invoke<string>('manager_voice_call_connect', {
						apiBase,
						token: fresh,
					});
				}

				if (closed) {
					cleanupListeners();
					await invoke<void>('manager_voice_call_close', { connId: id }).catch(
						() => undefined,
					);
					return;
				}
				connId = id;
				readyId = id;
				for (const item of buffered) {
					if (item.conn_id === id) {
						handlers.onMessage(item.payload);
					}
				}
			} catch (err) {
				cleanupListeners();
				throw err;
			}
		},

		async send(raw) {
			if (!connId) {
				throw new Error('Voice call transport is not connected');
			}
			await invoke<void>('manager_voice_call_send', {
				connId,
				payload: raw,
			});
		},

		async close() {
			closed = true;
			const id = connId;
			connId = null;
			cleanupListeners();
			if (id) {
				try {
					await invoke<void>('manager_voice_call_close', { connId: id });
				} catch {
					// Best-effort close.
				}
			}
		},
	};
}

export interface VoiceCallStartParams {
	callId?: string;
	workspaceId?: number;
	roomId?: string;
	machine?: string;
	language?: string;
	voice?: string;
	context?: VoiceCallContext;
}

export interface VoiceCallClientCallbacks {
	onPhaseChange: (phase: VoiceCallPhase) => void;
	onServerMessage: (msg: ServerWireMessage) => void;
	onError: (message: string) => void;
}

export interface VoiceCallClientOptions {
	reconnectDelaysMs?: number[];
	hangupSummaryTimeoutMs?: number;
	setTimeoutFn?: typeof setTimeout;
	clearTimeoutFn?: typeof clearTimeout;
}

const DEFAULT_RECONNECT_DELAYS = [500, 1500, 3000];
const DEFAULT_HANGUP_TIMEOUT_MS = 1500;
const TERMINAL_STARTUP_ERROR_CODES = new Set([
	'provider_unavailable',
	'call_id_in_use',
	'provider_open_failed',
]);

export function generateCallId(): string {
	const rand = Math.random().toString(36).slice(2, 10);
	return `vc_${Date.now().toString(36)}_${rand}`;
}

export class VoiceCallClient {
	private createTransport: () => VoiceCallTransport;
	private callbacks: VoiceCallClientCallbacks;
	private reconnectDelays: number[];
	private hangupSummaryTimeoutMs: number;
	private setTimer: typeof setTimeout;
	private clearTimer: typeof clearTimeout;

	private transport: VoiceCallTransport | null = null;
	private phase: VoiceCallPhase = 'idle';
	private startParams: VoiceCallStartParams | null = null;
	private callId = '';
	private reconnectAttempt = 0;
	private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
	private hangupResolve: ((summary: VoiceCallSummary | null) => void) | null =
		null;
	private hangupTimer: ReturnType<typeof setTimeout> | null = null;
	private intentionalClose = false;
	private connGen = 0;
	private pendingReliable: ClientWireMessage[] = [];
	private pumpingReliable = false;
	private reliableRetryTimer: ReturnType<typeof setTimeout> | null = null;
	private reliableRetryCount = 0;

	constructor(
		createTransport: () => VoiceCallTransport,
		callbacks: VoiceCallClientCallbacks,
		options: VoiceCallClientOptions = {},
	) {
		this.createTransport = createTransport;
		this.callbacks = callbacks;
		this.reconnectDelays =
			options.reconnectDelaysMs ?? DEFAULT_RECONNECT_DELAYS;
		this.hangupSummaryTimeoutMs =
			options.hangupSummaryTimeoutMs ?? DEFAULT_HANGUP_TIMEOUT_MS;
		this.setTimer = options.setTimeoutFn ?? setTimeout;
		this.clearTimer = options.clearTimeoutFn ?? clearTimeout;
	}

	getPhase(): VoiceCallPhase {
		return this.phase;
	}

	getCallId(): string {
		return this.callId;
	}

	isWebRtcActive(): boolean {
		return Boolean(this.transport?.isWebRtcActive?.());
	}

	async setInputDevice(deviceId: string): Promise<void> {
		if (this.transport?.setInputDevice) {
			await this.transport.setInputDevice(deviceId);
		}
	}

	async setOutputDevice(deviceId: string): Promise<void> {
		if (this.transport?.setOutputDevice) {
			await this.transport.setOutputDevice(deviceId);
		}
	}

	async start(params: VoiceCallStartParams): Promise<string> {
		this.clearReconnectTimer();
		this.connGen += 1;
		this.intentionalClose = false;
		this.reconnectAttempt = 0;
		this.pendingReliable = [];
		this.callId = params.callId || generateCallId();
		this.startParams = { ...params, callId: this.callId };
		this.setPhase('connecting');

		await this.openConnection();
		return this.callId;
	}

	private sendReliable(msg: ClientWireMessage): void {
		if (
			this.phase !== 'connected' &&
			this.phase !== 'connecting' &&
			this.phase !== 'reconnecting'
		) {
			return;
		}
		if (this.pendingReliable.length < 64) {
			this.pendingReliable.push(msg);
		}
		if (this.phase === 'connected') {
			void this.pumpReliable();
		}
	}

	private clearReliableRetryTimer(): void {
		if (this.reliableRetryTimer) {
			this.clearTimer(this.reliableRetryTimer);
			this.reliableRetryTimer = null;
		}
	}

	private async pumpReliable(): Promise<void> {
		if (this.pumpingReliable) return;
		this.pumpingReliable = true;
		try {
			while (
				this.phase === 'connected' &&
				this.transport &&
				this.pendingReliable.length > 0
			) {
				const next = this.pendingReliable[0];
				try {
					await this.transport.send(JSON.stringify(next));
					this.pendingReliable.shift();
					this.reliableRetryCount = 0;
				} catch {
					this.reliableRetryCount += 1;
					if (this.reliableRetryCount <= 3 && this.phase === 'connected') {
						this.clearReliableRetryTimer();
						this.reliableRetryTimer = this.setTimer(() => {
							this.reliableRetryTimer = null;
							void this.pumpReliable();
						}, 150);
					} else if (this.phase === 'connected') {
						this.reliableRetryCount = 0;
						await this.closeTransport();
						this.handleDisconnect({ error: 'Reliable control send failed' });
					}
					break;
				}
			}
		} finally {
			this.pumpingReliable = false;
		}
	}

	private flushReliable(): void {
		this.clearReliableRetryTimer();
		this.reliableRetryCount = 0;
		void this.pumpReliable();
	}

	send(msg: ClientWireMessage): void {
		if (
			!this.transport ||
			(this.phase !== 'connected' &&
				this.phase !== 'connecting' &&
				this.phase !== 'ending')
		) {
			return;
		}
		void this.transport.send(JSON.stringify(msg)).catch(() => undefined);
	}

	sendAudio(pcm16Base64: string): void {
		if (this.phase !== 'connected') return;
		this.send({ type: 'audio.append', pcm16_b64: pcm16Base64 });
	}

	sendBargeIn(): void {
		if (this.phase !== 'connected') return;
		this.send({ type: 'barge_in' });
	}

	sendMute(muted: boolean): void {
		if (this.phase !== 'connected') return;
		this.send({ type: 'mute', muted });
	}

	sendToolResult(
		toolCallId: string,
		ok: boolean,
		data?: unknown,
		error?: string,
	): void {
		this.sendReliable({
			type: 'tool.result',
			tool_call_id: toolCallId,
			ok,
			...(data !== undefined ? { data } : {}),
			...(error ? { error } : {}),
		});
	}

	sendConfirmResponse(confirmId: string, approved: boolean): void {
		this.sendReliable({
			type: 'confirm.response',
			confirm_id: confirmId,
			approved,
		});
	}

	sendSessionEvent(
		sessionId: string,
		name: string,
		event: SessionEventKind,
		summary: string,
	): void {
		this.sendReliable({
			type: 'session.event',
			session_id: sessionId,
			name,
			event,
			summary,
		});
	}

	sendContextUpdate(
		messages: VoiceContextUpdateMessage[],
		roomId?: string,
	): void {
		if (messages.length === 0) return;
		this.sendReliable({
			type: 'context.update',
			...(roomId ? { room_id: roomId } : {}),
			messages,
		});
	}

	sendScreenFrame(payload: {
		trigger: ScreenFrameTrigger;
		revision: number;
		mode: ScreenShareMode;
		mime?: 'image/jpeg';
		data_b64: string;
		width: number;
		height: number;
		app_name: string;
		window_title: string;
		ax_elements: AxElement[];
	}): void {
		if (this.phase !== 'connected') return;
		this.send({
			type: 'screen.frame',
			...payload,
			mime: payload.mime ?? 'image/jpeg',
		});
	}

	sendScreenMode(mode: ScreenShareMode, revision: number): void {
		this.sendReliable({
			type: 'screen.mode',
			mode,
			revision,
		});
	}

	sendScreenKilled(revision: number, reason: string): void {
		this.sendReliable({
			type: 'screen.cancel',
			revision,
			reason,
		});
	}

	async hangup(): Promise<VoiceCallSummary | null> {
		this.clearReconnectTimer();
		this.intentionalClose = true;
		this.pendingReliable = [];

		if (
			!this.transport ||
			this.phase === 'idle' ||
			this.phase === 'connecting' ||
			this.phase === 'reconnecting'
		) {
			this.connGen += 1;
			await this.closeTransport();
			this.setPhase('idle');
			return null;
		}

		this.setPhase('ending');
		const summaryPromise = new Promise<VoiceCallSummary | null>((resolve) => {
			this.hangupResolve = resolve;
			this.hangupTimer = this.setTimer(() => {
				this.resolveHangup(null);
			}, this.hangupSummaryTimeoutMs);
		});

		try {
			await this.transport.send(JSON.stringify({ type: 'call.hangup' }));
		} catch {
			this.resolveHangup(null);
		}

		const summary = await summaryPromise;
		this.connGen += 1;
		await this.closeTransport();
		this.setPhase('idle');
		return summary;
	}

	async destroy(): Promise<void> {
		this.clearReconnectTimer();
		this.connGen += 1;
		this.intentionalClose = true;
		this.pendingReliable = [];
		this.resolveHangup(null);
		await this.closeTransport();
		this.setPhase('idle');
	}

	private async openConnection(isReconnect = false): Promise<void> {
		const gen = this.connGen;
		await this.closeTransport();
		if (this.intentionalClose || gen !== this.connGen) return;

		const transport = this.createTransport();
		this.transport = transport;

		try {
			await transport.connect({
				onMessage: (raw) => {
					if (gen === this.connGen) this.handleIncoming(raw);
				},
				onClose: (info) => {
					if (gen === this.connGen) this.handleDisconnect(info);
				},
			});
		} catch (err) {
			if (this.transport === transport) {
				this.transport = null;
			}
			if (!isReconnect && !this.intentionalClose && gen === this.connGen) {
				const msg = err instanceof Error ? err.message : String(err);
				this.setPhase('error');
				this.callbacks.onError(msg);
			}
			throw err;
		}

		if (this.intentionalClose || gen !== this.connGen) {
			await transport.close();
			if (this.transport === transport) {
				this.transport = null;
			}
			return;
		}

		const p = this.startParams;
		if (!p) return;
		if (isReconnect) {
			this.callId = generateCallId();
		}

		await transport.send(
			JSON.stringify({
				type: 'call.start',
				call_id: this.callId,
				...(p.workspaceId !== undefined ? { workspace_id: p.workspaceId } : {}),
				...(p.roomId ? { room_id: p.roomId } : {}),
				...(p.machine ? { machine: p.machine } : {}),
				...(p.language ? { language: p.language } : {}),
				...(p.voice ? { voice: p.voice } : {}),
				...(p.context ? { context: p.context } : {}),
			} satisfies ClientWireMessage),
		);
	}

	private handleIncoming(raw: string): void {
		let parsed: ServerWireMessage;
		try {
			parsed = JSON.parse(raw) as ServerWireMessage;
		} catch {
			return;
		}
		if (
			!parsed ||
			typeof parsed !== 'object' ||
			typeof parsed.type !== 'string'
		) {
			return;
		}

		if (parsed.type === 'call.ready') {
			this.reconnectAttempt = 0;
			this.setPhase('connected');
			this.flushReliable();
		} else if (parsed.type === 'call.summary') {
			this.clearReconnectTimer();
			this.intentionalClose = true;
			this.pendingReliable = [];
			this.callbacks.onServerMessage(parsed);
			const wasHangingUp = this.hangupResolve !== null;
			this.resolveHangup(parsed);
			if (!wasHangingUp) {
				void this.closeTransport().finally(() => {
					this.setPhase('idle');
				});
			}
			return;
		} else if (parsed.type === 'error') {
			const errMsg = parsed.message || parsed.code;
			if (
				TERMINAL_STARTUP_ERROR_CODES.has(parsed.code) &&
				(this.phase === 'connecting' || this.phase === 'reconnecting')
			) {
				this.clearReconnectTimer();
				this.intentionalClose = true;
				this.pendingReliable = [];
				this.connGen += 1;
				this.callbacks.onServerMessage(parsed);
				this.callbacks.onError(errMsg);
				void this.closeTransport();
				this.setPhase('error');
				return;
			}
			this.callbacks.onError(errMsg);
		}

		this.callbacks.onServerMessage(parsed);
	}

	private handleDisconnect(info: {
		code?: number;
		reason?: string;
		error?: string;
	}): void {
		this.transport = null;

		if (
			this.intentionalClose ||
			this.phase === 'ending' ||
			this.phase === 'idle'
		) {
			this.resolveHangup(null);
			return;
		}

		if (
			this.reconnectAttempt < this.reconnectDelays.length &&
			this.startParams
		) {
			const delay = this.reconnectDelays[this.reconnectAttempt];
			this.reconnectAttempt += 1;
			this.setPhase('reconnecting');
			this.reconnectTimer = this.setTimer(() => {
				this.reconnectTimer = null;
				if (this.intentionalClose) return;
				void this.openConnection(true).catch(() => {
					this.handleDisconnect({ error: 'Reconnect failed' });
				});
			}, delay);
			return;
		}

		this.setPhase('error');
		this.callbacks.onError(
			info.error || info.reason || 'Voice call connection closed',
		);
	}

	private resolveHangup(summary: VoiceCallSummary | null): void {
		if (this.hangupTimer) {
			this.clearTimer(this.hangupTimer);
			this.hangupTimer = null;
		}
		if (this.hangupResolve) {
			const fn = this.hangupResolve;
			this.hangupResolve = null;
			fn(summary);
		}
	}

	private clearReconnectTimer(): void {
		this.clearReliableRetryTimer();
		if (this.reconnectTimer) {
			this.clearTimer(this.reconnectTimer);
			this.reconnectTimer = null;
		}
	}

	private async closeTransport(): Promise<void> {
		if (!this.transport) return;
		const t = this.transport;
		this.transport = null;
		await t.close();
	}

	private setPhase(next: VoiceCallPhase): void {
		if (this.phase === next) return;
		this.phase = next;
		this.callbacks.onPhaseChange(next);
	}
}
