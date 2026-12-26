import type { ServerWireMessage, VoiceCallPhase } from '../types';
import {
	VoiceCallClient,
	type VoiceCallTransport,
	type VoiceTransportHandlers,
} from '../voiceCallClient';

class FakeTransport implements VoiceCallTransport {
	handlers: VoiceTransportHandlers | null = null;
	sent: string[] = [];
	closed = false;
	failConnect = false;

	async connect(handlers: VoiceTransportHandlers): Promise<void> {
		if (this.failConnect) {
			throw new Error('connect failed');
		}
		this.handlers = handlers;
	}

	async send(raw: string): Promise<void> {
		this.sent.push(raw);
	}

	async close(): Promise<void> {
		this.closed = true;
	}

	emitServer(msg: ServerWireMessage): void {
		this.handlers?.onMessage(JSON.stringify(msg));
	}

	emitDrop(error = 'dropped'): void {
		this.handlers?.onClose({ error });
	}
}

describe('VoiceCallClient', () => {
	it('handles full lifecycle: start -> ready -> audio/mute/barge_in -> hangup summary', async () => {
		const transports: FakeTransport[] = [];
		const phases: VoiceCallPhase[] = [];
		const messages: ServerWireMessage[] = [];

		const client = new VoiceCallClient(
			() => {
				const t = new FakeTransport();
				transports.push(t);
				return t;
			},
			{
				onPhaseChange: (p) => phases.push(p),
				onServerMessage: (m) => messages.push(m),
				onError: jest.fn(),
			},
			{ hangupSummaryTimeoutMs: 200 },
		);

		const callId = await client.start({
			callId: 'vc_test_1',
			roomId: 'manager:mac',
			machine: 'mac',
			language: 'en',
			context: {
				room_name: 'Manager',
				room_kind: 'manager',
				recent_messages: [{ role: 'user', text: 'hello' }],
				sessions: [
					{
						id: 's1',
						name: 'API',
						machine: 'mac',
						agent: 'codex',
						status: 'working',
					},
				],
			},
		});
		expect(callId).toBe('vc_test_1');
		expect(JSON.parse(transports[0].sent[0])).toEqual({
			type: 'call.start',
			call_id: 'vc_test_1',
			room_id: 'manager:mac',
			machine: 'mac',
			language: 'en',
			context: {
				room_name: 'Manager',
				room_kind: 'manager',
				recent_messages: [{ role: 'user', text: 'hello' }],
				sessions: [
					{
						id: 's1',
						name: 'API',
						machine: 'mac',
						agent: 'codex',
						status: 'working',
					},
				],
			},
		});

		transports[0].emitServer({
			type: 'call.ready',
			call_id: 'vc_test_1',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 123,
		});
		expect(client.getPhase()).toBe('connected');

		client.sendAudio('AAAA');
		client.sendMute(true);
		client.sendBargeIn();
		expect(transports[0].sent.slice(1).map((s) => JSON.parse(s))).toEqual([
			{ type: 'audio.append', pcm16_b64: 'AAAA' },
			{ type: 'mute', muted: true },
			{ type: 'barge_in' },
		]);

		const hangupPromise = client.hangup();
		await Promise.resolve();
		const lastSent = transports[0].sent[transports[0].sent.length - 1];
		expect(JSON.parse(lastSent)).toEqual({
			type: 'call.hangup',
		});

		transports[0].emitServer({
			type: 'call.summary',
			call_id: 'vc_test_1',
			duration_sec: 42,
			transcript: [{ role: 'user', text: 'Hi' }],
			actions: [],
			summary_md: '**Summary**',
		});

		const summary = await hangupPromise;
		expect(summary?.call_id).toBe('vc_test_1');
		expect(summary?.duration_sec).toBe(42);
		expect(transports[0].closed).toBe(true);
		expect(client.getPhase()).toBe('idle');
		expect(phases).toEqual(['connecting', 'connected', 'ending', 'idle']);
		expect(messages.some((m) => m.type === 'call.summary')).toBe(true);
	});

	it('reconnects with bounded backoff on transient drop and stops on exhaustion', async () => {
		jest.useFakeTimers();
		const transports: FakeTransport[] = [];
		const errors: string[] = [];

		const client = new VoiceCallClient(
			() => {
				const t = new FakeTransport();
				if (transports.length >= 2) {
					t.failConnect = true;
				}
				transports.push(t);
				return t;
			},
			{
				onPhaseChange: jest.fn(),
				onServerMessage: jest.fn(),
				onError: (e) => errors.push(e),
			},
			{ reconnectDelaysMs: [100, 200] },
		);

		await client.start({ callId: 'vc_retry' });
		transports[0].emitServer({
			type: 'call.ready',
			call_id: 'vc_retry',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});

		// First drop -> reconnects after 100ms
		transports[0].emitDrop('network blip');
		expect(client.getPhase()).toBe('reconnecting');

		await jest.advanceTimersByTimeAsync(100);
		expect(transports).toHaveLength(2);
		const reconnectCallId = JSON.parse(transports[1].sent[0]).call_id as string;
		expect(reconnectCallId).not.toBe('vc_retry');
		expect(reconnectCallId.startsWith('vc_')).toBe(true);

		// Reconnect succeeds -> resets backoff
		transports[1].emitServer({
			type: 'call.ready',
			call_id: reconnectCallId,
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 2,
		});
		expect(client.getPhase()).toBe('connected');

		// Drop again, all subsequent connects fail -> exhausts retries and errors
		transports[1].emitDrop('down');
		expect(client.getPhase()).toBe('reconnecting');
		await jest.advanceTimersByTimeAsync(100);
		await jest.advanceTimersByTimeAsync(200);

		expect(client.getPhase()).toBe('error');
		expect(errors.length).toBeGreaterThan(0);

		await client.destroy();
		jest.useRealTimers();
	});

	it('treats server-initiated call.summary as terminal and does not reconnect', async () => {
		const transports: FakeTransport[] = [];
		const client = new VoiceCallClient(
			() => {
				const t = new FakeTransport();
				transports.push(t);
				return t;
			},
			{
				onPhaseChange: jest.fn(),
				onServerMessage: jest.fn(),
				onError: jest.fn(),
			},
		);

		await client.start({ callId: 'vc_term' });
		transports[0].emitServer({
			type: 'call.ready',
			call_id: 'vc_term',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});
		transports[0].emitServer({
			type: 'call.summary',
			call_id: 'vc_term',
			duration_sec: 10,
			transcript: [],
			actions: [],
			summary_md: 'Done',
		});
		await Promise.resolve();
		await Promise.resolve();
		transports[0].emitDrop('server closed');

		expect(transports[0].closed).toBe(true);
		expect(client.getPhase()).toBe('idle');
		expect(transports).toHaveLength(1);
	});

	it('closes late connection and skips call.start when hung up mid-connect', async () => {
		let resolveConnect!: () => void;
		const sent: string[] = [];
		let closed = false;
		const transport: VoiceCallTransport = {
			connect: () =>
				new Promise<void>((resolve) => {
					resolveConnect = resolve;
				}),
			send: async (raw) => {
				sent.push(raw);
			},
			close: async () => {
				closed = true;
			},
		};

		const client = new VoiceCallClient(() => transport, {
			onPhaseChange: jest.fn(),
			onServerMessage: jest.fn(),
			onError: jest.fn(),
		});

		const startPromise = client.start({ callId: 'vc_abort' });
		await Promise.resolve();
		await client.destroy();
		resolveConnect();
		await startPromise;

		expect(closed).toBe(true);
		expect(sent).toHaveLength(0);
		expect(client.getPhase()).toBe('idle');
	});

	it('queues reliable control messages during reconnect and flushes on call.ready', async () => {
		jest.useFakeTimers();
		const transports: FakeTransport[] = [];
		const client = new VoiceCallClient(
			() => {
				const t = new FakeTransport();
				transports.push(t);
				return t;
			},
			{
				onPhaseChange: jest.fn(),
				onServerMessage: jest.fn(),
				onError: jest.fn(),
			},
			{ reconnectDelaysMs: [50] },
		);

		await client.start({ callId: 'vc_queue' });
		transports[0].emitServer({
			type: 'call.ready',
			call_id: 'vc_queue',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});

		transports[0].emitDrop('blip');
		expect(client.getPhase()).toBe('reconnecting');

		client.sendConfirmResponse('cf_9', true);
		client.sendSessionEvent('s1', 'API', 'completed', 'Done');

		await jest.advanceTimersByTimeAsync(50);
		transports[1].emitServer({
			type: 'call.ready',
			call_id: 'vc_queue',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 2,
		});
		await Promise.resolve();
		await Promise.resolve();

		const parsed = transports[1].sent.map((s) => JSON.parse(s));
		expect(parsed).toContainEqual({
			type: 'confirm.response',
			confirm_id: 'cf_9',
			approved: true,
		});
		expect(parsed).toContainEqual({
			type: 'session.event',
			session_id: 's1',
			name: 'API',
			event: 'completed',
			summary: 'Done',
		});

		await client.destroy();
		jest.useRealTimers();
	});

	it.each(['provider_unavailable', 'call_id_in_use', 'provider_open_failed'])(
		'treats terminal WS startup error %s as fatal without reconnecting',
		async (code) => {
			const transports: FakeTransport[] = [];
			const errors: string[] = [];
			const client = new VoiceCallClient(
				() => {
					const t = new FakeTransport();
					transports.push(t);
					return t;
				},
				{
					onPhaseChange: jest.fn(),
					onServerMessage: jest.fn(),
					onError: (e) => errors.push(e),
				},
				{ reconnectDelaysMs: [50, 100] },
			);

			await client.start({ callId: 'vc_fatal' });
			transports[0].emitServer({
				type: 'error',
				code,
				message: `Fatal: ${code}`,
			});
			await Promise.resolve();

			expect(client.getPhase()).toBe('error');
			expect(transports[0].closed).toBe(true);
			expect(errors).toContain(`Fatal: ${code}`);
			expect(transports).toHaveLength(1);
		},
	);
});
