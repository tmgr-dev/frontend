import { VoiceAudioEngine } from '../voice/audioEngine';
import type { ScreenAssistBridge } from '../voice/screenAssistBridge';
import type {
	CapturedScreenFrame,
	ClientWireMessage,
	LocalFastCommandOutcome,
	ScreenAssistActionResult,
	ScreenAssistStatus,
	ScreenFrameTrigger,
	ScreenShareMode,
	ServerWireMessage,
} from '../voice/types';
import { createVoiceCallController } from '../voice/useVoiceCall';
import type {
	VoiceCallTransport,
	VoiceTransportHandlers,
} from '../voice/voiceCallClient';

class MockTransport implements VoiceCallTransport {
	handlers: VoiceTransportHandlers | null = null;
	sent: ClientWireMessage[] = [];
	closed = false;

	async connect(handlers: VoiceTransportHandlers): Promise<void> {
		this.handlers = handlers;
	}

	async send(raw: string): Promise<void> {
		this.sent.push(JSON.parse(raw) as ClientWireMessage);
	}

	async close(): Promise<void> {
		this.closed = true;
	}

	emit(msg: ServerWireMessage): void {
		this.handlers?.onMessage(JSON.stringify(msg));
	}
}

function createFakeAudio(): VoiceAudioEngine {
	return {
		start: jest.fn(async () => undefined),
		stop: jest.fn(async () => undefined),
		setMuted: jest.fn(),
		setAssistantSpeaking: jest.fn(),
		enqueuePlayback: jest.fn(),
		clearPlayback: jest.fn(),
		listDevices: jest.fn(async () => ({ inputs: [], outputs: [] })),
		setInputDevice: jest.fn(async () => undefined),
		setOutputDevice: jest.fn(async () => undefined),
	} as unknown as VoiceAudioEngine;
}

interface MockScreenAssist {
	bridge: ScreenAssistBridge;
	captureCalls: ScreenFrameTrigger[];
	highlightCalls: Array<Record<string, unknown>>;
	actionCalls: Array<Record<string, unknown>>;
	cancelCalls: Array<number | undefined>;
	localCommandCalls: string[];
	triggerKilled: (revision: number) => void;
	setCaptureError: (err: Error | null) => void;
	setLocalOutcome: (outcome: LocalFastCommandOutcome) => void;
}

function createMockScreenAssist(): MockScreenAssist {
	let mode: ScreenShareMode = 'off';
	let revision = 1;
	let killedCb: ((payload: { revision: number }) => void) | null = null;
	let captureError: Error | null = null;
	let localOutcome: LocalFastCommandOutcome = { matched: false };

	const captureCalls: ScreenFrameTrigger[] = [];
	const highlightCalls: Array<Record<string, unknown>> = [];
	const actionCalls: Array<Record<string, unknown>> = [];
	const cancelCalls: Array<number | undefined> = [];
	const localCommandCalls: string[] = [];

	const sampleFrame = (): CapturedScreenFrame => ({
		data_b64: 'ZmFrZV9qcGVn',
		width: 1280,
		height: 720,
		app_name: 'Safari',
		window_title: 'TMGR Docs',
		luma_thumb: [100, 100],
		ax_elements: [
			{
				id: 'e1',
				role: 'AXButton',
				label: 'Save',
				x: 100,
				y: 200,
				w: 80,
				h: 32,
			},
		],
	});

	const bridge: ScreenAssistBridge = {
		async setMode(next: ScreenShareMode): Promise<ScreenAssistStatus> {
			if (mode !== next && (mode === 'do' || next === 'off')) {
				revision += 1;
			}
			mode = next;
			return { mode, revision, killed: false };
		},
		async captureFrame(
			trigger: ScreenFrameTrigger,
		): Promise<CapturedScreenFrame> {
			captureCalls.push(trigger);
			if (captureError) throw captureError;
			return sampleFrame();
		},
		async highlight(params): Promise<void> {
			highlightCalls.push(params as unknown as Record<string, unknown>);
		},
		async executeAction(
			req: Record<string, unknown>,
		): Promise<ScreenAssistActionResult> {
			actionCalls.push(req);
			return { ok: true, screen_changed: true, revision };
		},
		async cancel(rev?: number): Promise<ScreenAssistStatus> {
			cancelCalls.push(rev);
			revision = Math.max(revision, rev ?? 0) + 1;
			return { mode, revision, killed: false };
		},
		async kill(): Promise<ScreenAssistStatus> {
			mode = 'off';
			revision += 1;
			return { mode, revision, killed: true };
		},
		async tryLocalCommand(
			transcript: string,
		): Promise<LocalFastCommandOutcome> {
			localCommandCalls.push(transcript);
			return localOutcome;
		},
		async onKilled(cb) {
			killedCb = cb;
			return () => {
				killedCb = null;
			};
		},
	};

	return {
		bridge,
		captureCalls,
		highlightCalls,
		actionCalls,
		cancelCalls,
		localCommandCalls,
		triggerKilled: (rev: number) => killedCb?.({ revision: rev }),
		setCaptureError: (err: Error | null) => {
			captureError = err;
		},
		setLocalOutcome: (outcome: LocalFastCommandOutcome) => {
			localOutcome = outcome;
		},
	};
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe('Voice Call Stage 2 — Screen Assist', () => {
	test('Smart Screen Diff sends 0 frames during silence and fires on speech_start, post_action, manual', async () => {
		const transport = new MockTransport();
		const sa = createMockScreenAssist();
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: sa.bridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_1',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();

		// Silence with screen share OFF -> 0 frames
		ctrl.onSpeechStart();
		await flush();
		expect(sa.captureCalls).toEqual([]);

		// Enable screen share -> defaults to show_me + initial manual frame
		await ctrl.toggleScreenShare();
		await flush();
		expect(ctrl.state.screenShareMode).toBe('show_me');
		expect(sa.captureCalls).toEqual(['manual']);

		// No speech -> still no extra frames during silence
		await flush();
		expect(sa.captureCalls).toEqual(['manual']);

		// Speech starts -> sends speech_start frame
		ctrl.onSpeechStart();
		await flush();
		expect(sa.captureCalls).toEqual(['manual', 'speech_start']);
		const frameMsgs = transport.sent.filter((m) => m.type === 'screen.frame');
		expect(frameMsgs).toHaveLength(2);
		expect(frameMsgs[1]).toMatchObject({
			type: 'screen.frame',
			trigger: 'speech_start',
			mode: 'show_me',
			mime: 'image/jpeg',
			app_name: 'Safari',
			ax_elements: [expect.objectContaining({ id: 'e1', label: 'Save' })],
		});

		// Switch to Do mode and execute screen_action -> triggers post_action frame
		await ctrl.setScreenShareMode('do');
		await flush();
		const beforeCount = sa.captureCalls.length;
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_act_1',
			name: 'screen_action',
			args: { action: 'click', element_id: 'e1' },
		});
		await flush();
		expect(sa.actionCalls).toHaveLength(1);
		expect(sa.captureCalls.slice(beforeCount)).toEqual(['post_action']);

		await ctrl.dispose();
	});

	test('VoiceAudioEngine fires onSpeechStart on speech and never during silence', () => {
		let now = 2000;
		const onSpeechStart = jest.fn();
		const engine = new VoiceAudioEngine(
			{
				onAudioChunk: jest.fn(),
				onBargeIn: jest.fn(),
				onSpeechStart,
			},
			{ now: () => now },
		);

		// Simulate active running state with a fake AudioContext sampleRate
		(
			engine as unknown as { running: boolean; ctx: { sampleRate: number } }
		).running = true;
		(engine as unknown as { ctx: { sampleRate: number } }).ctx = {
			sampleRate: 24000,
		};

		const silence = new Float32Array(480).fill(0.001);
		const speech = new Float32Array(480).fill(0.08);

		for (let i = 0; i < 10; i++) {
			now += 20;
			engine.processInputFrame(silence);
		}
		expect(onSpeechStart).toHaveBeenCalledTimes(0);

		now += 20;
		engine.processInputFrame(speech);
		now += 20;
		engine.processInputFrame(speech);
		expect(onSpeechStart).toHaveBeenCalledTimes(1);

		// Continuous speech does not re-fire
		now += 20;
		engine.processInputFrame(speech);
		expect(onSpeechStart).toHaveBeenCalledTimes(1);

		// After silence gap + cooldown, next utterance fires again
		now += 1500;
		engine.processInputFrame(silence);
		now += 20;
		engine.processInputFrame(speech);
		now += 20;
		engine.processInputFrame(speech);
		expect(onSpeechStart).toHaveBeenCalledTimes(2);
	});

	test('Show me vs Do mode gates screen_action while allowing screen_highlight', async () => {
		const transport = new MockTransport();
		const sa = createMockScreenAssist();
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: sa.bridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_2',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();

		await ctrl.toggleScreenShare();
		await flush();
		expect(ctrl.state.screenShareMode).toBe('show_me');

		// screen_highlight works in show_me
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_hl_1',
			name: 'screen_highlight',
			args: { x: 100, y: 200, w: 80, h: 32, label: 'Save', element_id: 'e1' },
		});
		await flush();
		expect(sa.highlightCalls).toHaveLength(1);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_hl_1',
			),
		).toMatchObject({ ok: true });

		// screen_action is REJECTED in show_me
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_act_denied',
			name: 'screen_action',
			args: { action: 'click', element_id: 'e1' },
		});
		await flush();
		expect(sa.actionCalls).toHaveLength(0);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_act_denied',
			),
		).toMatchObject({
			ok: false,
			error: 'Screen control requires Do mode',
		});

		await ctrl.dispose();
	});

	test('handles screen.cancel and screen-assist:killed event cleanly', async () => {
		const transport = new MockTransport();
		const sa = createMockScreenAssist();
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: sa.bridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_3',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();
		await ctrl.setScreenShareMode('do');
		await flush();

		// Backend barge-in / screen.cancel increments revision
		transport.emit({
			type: 'screen.cancel',
			revision: 5,
			reason: 'barge_in',
		});
		await flush();
		expect(sa.cancelCalls).toEqual([5]);
		expect(ctrl.state.screenRevision).toBe(6);

		// Global Esc kill-switch event reverts mode to off and notifies server
		sa.triggerKilled(7);
		await flush();
		expect(ctrl.state.screenShareMode).toBe('off');
		expect(ctrl.state.screenRevision).toBe(7);
		expect(ctrl.state.screenError).toBe('killed');
		expect(
			transport.sent.some(
				(m) =>
					m.type === 'screen.cancel' &&
					m.revision === 7 &&
					m.reason === 'escape_kill_switch',
			),
		).toBe(true);

		await ctrl.dispose();
	});

	test('Zero-LLM local fast path runs only on final user transcripts in Do mode', async () => {
		const transport = new MockTransport();
		const sa = createMockScreenAssist();
		sa.setLocalOutcome({
			matched: true,
			action: {
				kind: 'click',
				element_id: 'e1',
				label: 'Save',
				x: 140,
				y: 216,
			},
			result: { ok: true, screen_changed: true, revision: 2 },
		});
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: sa.bridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_4',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();

		// In show_me mode -> does NOT run local fast path
		await ctrl.setScreenShareMode('show_me');
		transport.emit({
			type: 'transcript.delta',
			role: 'user',
			item_id: 'u1',
			text: 'Click Save',
			final: true,
		});
		await flush();
		expect(sa.localCommandCalls).toEqual([]);

		// In Do mode -> non-final delta does NOT run; final user transcript DOES run + captures post_action
		await ctrl.setScreenShareMode('do');
		await flush();
		const beforeCaptures = sa.captureCalls.length;
		transport.emit({
			type: 'transcript.delta',
			role: 'user',
			item_id: 'u2',
			text: 'Click',
			final: false,
		});
		await flush();
		expect(sa.localCommandCalls).toEqual([]);

		transport.emit({
			type: 'transcript.delta',
			role: 'user',
			item_id: 'u2',
			text: 'Click Save',
			final: true,
		});
		await flush();
		expect(sa.localCommandCalls).toEqual(['Click Save']);
		expect(sa.captureCalls.slice(beforeCaptures)).toEqual(['post_action']);

		await ctrl.dispose();
	});

	test('excluded_app capture error sets screenError without breaking the call', async () => {
		const transport = new MockTransport();
		const sa = createMockScreenAssist();
		sa.setCaptureError(new Error('excluded_app'));
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: sa.bridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_5',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();

		await ctrl.toggleScreenShare();
		await flush();
		expect(ctrl.state.phase).toBe('connected');
		expect(ctrl.state.screenError).toBe('excluded_app');
		expect(
			transport.sent.filter((m) => m.type === 'screen.frame'),
		).toHaveLength(0);

		await ctrl.dispose();
	});

	test('serializes concurrent screen captures without overlap', async () => {
		const transport = new MockTransport();
		let activeCaptures = 0;
		let maxConcurrent = 0;
		const resolvers: Array<() => void> = [];
		const base = createMockScreenAssist();
		const serializedBridge: ScreenAssistBridge = {
			...base.bridge,
			async captureFrame(trigger) {
				activeCaptures += 1;
				maxConcurrent = Math.max(maxConcurrent, activeCaptures);
				await new Promise<void>((resolve) => {
					resolvers.push(resolve);
				});
				activeCaptures -= 1;
				return base.bridge.captureFrame(trigger);
			},
		};

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: createFakeAudio(),
			screenAssist: serializedBridge,
		});

		await ctrl.startCall({});
		transport.emit({
			type: 'call.ready',
			call_id: 'vc_6',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: Date.now(),
		});
		await flush();

		await ctrl.toggleScreenShare();
		expect(activeCaptures).toBe(1);
		ctrl.onSpeechStart();
		const secondPromise = ctrl.refreshScreenFrame();
		expect(maxConcurrent).toBe(1);

		resolvers.shift()?.();
		await flush();
		expect(maxConcurrent).toBe(1);
		expect(activeCaptures).toBe(1);

		resolvers.shift()?.();
		await secondPromise;
		await flush();
		expect(activeCaptures).toBe(0);
		expect(maxConcurrent).toBe(1);
		expect(base.captureCalls).toEqual(['manual', 'manual']);

		await ctrl.dispose();
	});
});
