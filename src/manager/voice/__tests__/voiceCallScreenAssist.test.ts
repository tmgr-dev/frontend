import type { VoiceAudioEngine } from '../audioEngine';
import type { ScreenAssistBridge } from '../screenAssistBridge';
import type {
	CapturedScreenFrame,
	ClientWireMessage,
	LocalFastCommandOutcome,
	ScreenAssistActionResult,
	ScreenAssistStatus,
	ScreenFrameTrigger,
	ScreenShareMode,
	ServerWireMessage,
} from '../types';
import { createVoiceCallController } from '../useVoiceCall';
import type {
	VoiceCallTransport,
	VoiceTransportHandlers,
} from '../voiceCallClient';

class MockTransport implements VoiceCallTransport {
	handlers: VoiceTransportHandlers | null = null;
	sent: ClientWireMessage[] = [];

	async connect(handlers: VoiceTransportHandlers): Promise<void> {
		this.handlers = handlers;
	}

	async send(raw: string): Promise<void> {
		this.sent.push(JSON.parse(raw) as ClientWireMessage);
	}

	async close(): Promise<void> {
		// no-op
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

interface StatefulScreenAssistHarness {
	bridge: ScreenAssistBridge;
	captureCalls: Array<{ trigger: ScreenFrameTrigger; revision: number }>;
	actionCalls: Array<Record<string, unknown>>;
	triggerKilled: () => number;
	setExcludedApp: (excluded: boolean) => void;
	clearLastCapture: () => void;
	setNextActionError: (error: string | null, bumpRev?: boolean) => void;
	setNextLocalCommand: (
		outcome: ((currentRev: number) => LocalFastCommandOutcome) | null,
	) => void;
	pauseNextCapture: () => () => void;
}

function createStatefulScreenAssist(): StatefulScreenAssistHarness {
	let mode: ScreenShareMode = 'off';
	let revision = 1;
	let killed = false;
	let lastCaptureRev: number | null = null;
	let excludedApp = false;
	let nextActionError: { error: string; bumpRev: boolean } | null = null;
	let nextLocalCommand:
		((currentRev: number) => LocalFastCommandOutcome) | null = null;
	let pendingCaptureRelease: (() => void) | null = null;
	let pendingCaptureGate: Promise<void> | null = null;
	let killedCb: ((payload: { revision: number }) => void) | null = null;

	const captureCalls: Array<{ trigger: ScreenFrameTrigger; revision: number }> =
		[];
	const actionCalls: Array<Record<string, unknown>> = [];

	const bridge: ScreenAssistBridge = {
		async setMode(next: ScreenShareMode): Promise<ScreenAssistStatus> {
			const prev = mode;
			mode = next;
			if (next !== 'off') {
				killed = false;
			}
			if (prev !== next && (prev === 'do' || next === 'do' || next === 'off')) {
				revision += 1;
			}
			if (prev !== next) {
				lastCaptureRev = null;
			}
			return { mode, revision, killed };
		},
		async captureFrame(
			trigger: ScreenFrameTrigger,
		): Promise<CapturedScreenFrame> {
			const startRev = revision;
			captureCalls.push({ trigger, revision: startRev });
			if (pendingCaptureGate) {
				const gate = pendingCaptureGate;
				pendingCaptureGate = null;
				await gate;
			}
			if (excludedApp) {
				throw new Error('excluded_app');
			}
			if (mode === 'off') {
				throw new Error('screen_share_off');
			}
			if (revision === startRev) {
				lastCaptureRev = startRev;
			}
			return sampleFrame();
		},
		async highlight(): Promise<void> {
			// no-op
		},
		async executeAction(
			req: Record<string, unknown>,
		): Promise<ScreenAssistActionResult> {
			actionCalls.push(req);
			if (killed) {
				return { ok: false, screen_changed: false, error: 'killed', revision };
			}
			if (mode !== 'do') {
				return {
					ok: false,
					screen_changed: false,
					error: 'mode_not_do',
					revision,
				};
			}
			if (excludedApp) {
				return {
					ok: false,
					screen_changed: false,
					error: 'excluded_app',
					revision,
				};
			}
			if (nextActionError) {
				const err = nextActionError;
				nextActionError = null;
				if (err.bumpRev) {
					revision += 1;
				}
				return {
					ok: false,
					screen_changed: false,
					error: err.error,
					revision,
				};
			}
			if (typeof req.revision !== 'number') {
				return {
					ok: false,
					screen_changed: false,
					error: 'missing_revision',
					revision,
				};
			}
			if (req.revision !== revision) {
				return {
					ok: false,
					screen_changed: false,
					error: 'stale_revision',
					revision,
				};
			}
			if (lastCaptureRev === null) {
				return {
					ok: false,
					screen_changed: false,
					error: 'no_capture',
					revision,
				};
			}
			if (lastCaptureRev !== revision) {
				return {
					ok: false,
					screen_changed: false,
					error: 'stale_revision',
					revision,
				};
			}
			return { ok: true, screen_changed: true, revision };
		},
		async cancel(rev?: number): Promise<ScreenAssistStatus> {
			revision =
				typeof rev === 'number' ? Math.max(revision, rev) : revision + 1;
			return { mode, revision, killed };
		},
		async kill(): Promise<ScreenAssistStatus> {
			killed = true;
			mode = 'off';
			revision += 1;
			return { mode, revision, killed };
		},
		async tryLocalCommand(): Promise<LocalFastCommandOutcome> {
			if (nextLocalCommand) {
				const fn = nextLocalCommand;
				nextLocalCommand = null;
				const outcome = fn(revision);
				if (outcome.matched && outcome.result?.ok) {
					revision = outcome.result.revision;
				}
				return outcome;
			}
			return { matched: false };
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
		actionCalls,
		triggerKilled: () => {
			killed = true;
			mode = 'off';
			revision += 1;
			killedCb?.({ revision });
			return revision;
		},
		setExcludedApp: (val: boolean) => {
			excludedApp = val;
		},
		clearLastCapture: () => {
			lastCaptureRev = null;
		},
		setNextActionError: (error: string | null, bumpRev = false) => {
			nextActionError = error ? { error, bumpRev } : null;
		},
		setNextLocalCommand: (fn) => {
			nextLocalCommand = fn;
		},
		pauseNextCapture: () => {
			pendingCaptureGate = new Promise<void>((resolve) => {
				pendingCaptureRelease = resolve;
			});
			return () => {
				pendingCaptureRelease?.();
				pendingCaptureRelease = null;
			};
		},
	};
}

const flush = () => new Promise((r) => setTimeout(r, 0));

async function startConnectedCall(sa: StatefulScreenAssistHarness) {
	const transport = new MockTransport();
	const ctrl = createVoiceCallController({
		createTransport: () => transport,
		audioEngine: createFakeAudio(),
		screenAssist: sa.bridge,
	});
	await ctrl.startCall({});
	transport.emit({
		type: 'call.ready',
		call_id: 'vc_stale',
		provider: 'openai',
		sample_rate: 24000,
		server_time_ms: Date.now(),
	});
	await flush();
	return { transport, ctrl };
}

describe('Voice Call Screen Assist — stale revision & mode switch recovery', () => {
	test('switching Show me -> Do populates last_capture at new revision even with in-flight Show me capture, and screen_action succeeds on first try', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		const releaseShowMeCapture = sa.pauseNextCapture();
		await ctrl.setScreenShareMode('show_me');
		expect(sa.captureCalls).toEqual([{ trigger: 'manual', revision: 1 }]);

		await ctrl.setScreenShareMode('do');
		expect(ctrl.state.screenShareMode).toBe('do');
		expect(ctrl.state.screenRevision).toBe(2);

		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_first_try',
			name: 'screen_action',
			args: { action: 'click', x: 100, y: 200, revision: 1 },
		});
		await flush();

		releaseShowMeCapture();
		await flush();
		await flush();

		expect(sa.captureCalls.slice(0, 2)).toEqual([
			{ trigger: 'manual', revision: 1 },
			{ trigger: 'mode_change', revision: 2 },
		]);
		expect(sa.actionCalls).toHaveLength(1);
		expect(sa.actionCalls[0]).toMatchObject({
			action: 'click',
			x: 100,
			y: 200,
			revision: 2,
		});
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_first_try',
			),
		).toMatchObject({
			ok: true,
			data: { screen_changed: true, revision: 2 },
		});

		await ctrl.dispose();
	});

	test('missing capture triggers one stale_recovery capture + single retry and succeeds', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		await ctrl.setScreenShareMode('do');
		await flush();
		sa.clearLastCapture();
		const beforeCaptures = sa.captureCalls.length;

		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_recover_once',
			name: 'screen_action',
			args: { action: 'click', x: 50, y: 80, revision: 1 },
		});
		await flush();
		await flush();

		expect(sa.actionCalls).toHaveLength(2);
		expect(sa.captureCalls[beforeCaptures]).toEqual({
			trigger: 'stale_recovery',
			revision: 2,
		});
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_recover_once',
			),
		).toMatchObject({
			ok: true,
			data: { screen_changed: true, revision: 2 },
		});

		await ctrl.dispose();
	});

	test('target_changed and stale_revision refresh capture cleanly without looping or blind retries', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		await ctrl.setScreenShareMode('do');
		await flush();

		sa.setNextActionError('target_changed', false);
		const beforeTargetChanged = sa.captureCalls.length;
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_target_changed',
			name: 'screen_action',
			args: { action: 'type', text: 'hello' },
		});
		await flush();
		await flush();

		expect(sa.actionCalls).toHaveLength(1);
		expect(sa.captureCalls.slice(beforeTargetChanged)).toEqual([
			{ trigger: 'stale_recovery', revision: 2 },
		]);
		expect(
			transport.sent.find(
				(m) =>
					m.type === 'tool.result' && m.tool_call_id === 'tc_target_changed',
			),
		).toMatchObject({
			ok: false,
			error: 'target_changed',
		});

		sa.setNextActionError('stale_revision', true);
		const beforeStale = sa.captureCalls.length;
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_stale_rev',
			name: 'screen_action',
			args: { action: 'scroll', dy: -200, revision: 2 },
		});
		await flush();
		await flush();

		expect(ctrl.state.screenRevision).toBe(3);
		expect(sa.actionCalls).toHaveLength(2);
		expect(sa.captureCalls.slice(beforeStale)).toEqual([
			{ trigger: 'stale_recovery', revision: 3 },
		]);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_stale_rev',
			),
		).toMatchObject({
			ok: false,
			error: 'stale_revision',
		});

		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_after_recovery',
			name: 'screen_action',
			args: { action: 'scroll', dy: -200, revision: 1 },
		});
		await flush();
		await flush();

		expect(
			transport.sent.find(
				(m) =>
					m.type === 'tool.result' && m.tool_call_id === 'tc_after_recovery',
			),
		).toMatchObject({
			ok: true,
			data: { screen_changed: true, revision: 3 },
		});

		await ctrl.dispose();
	});

	test('Esc-kill and excluded apps strictly block screen_action with zero retries', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		await ctrl.setScreenShareMode('do');
		await flush();

		sa.setExcludedApp(true);
		const capturesBeforeExcluded = sa.captureCalls.length;
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_excluded',
			name: 'screen_action',
			args: { action: 'click', x: 100, y: 100 },
		});
		await flush();
		await flush();

		expect(sa.actionCalls).toHaveLength(1);
		expect(sa.captureCalls.length).toBe(capturesBeforeExcluded);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_excluded',
			),
		).toMatchObject({
			ok: false,
			error: 'excluded_app',
		});

		sa.setExcludedApp(false);
		sa.triggerKilled();
		await flush();
		const actionsBeforeKill = sa.actionCalls.length;
		const capturesBeforeKill = sa.captureCalls.length;

		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_after_kill',
			name: 'screen_action',
			args: { action: 'click', x: 100, y: 100 },
		});
		await flush();

		expect(sa.actionCalls.length).toBe(actionsBeforeKill);
		expect(sa.captureCalls.length).toBe(capturesBeforeKill);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_after_kill',
			),
		).toMatchObject({
			ok: false,
			error: 'killed',
		});

		// Re-enabling Do mode still rejects replayed pre-kill revisions
		await ctrl.setScreenShareMode('do');
		await flush();
		const actionsAfterReenable = sa.actionCalls.length;
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_pre_kill_replay',
			name: 'screen_action',
			args: { action: 'click', x: 100, y: 100, revision: 2 },
		});
		await flush();

		expect(sa.actionCalls.length).toBe(actionsAfterReenable);
		expect(
			transport.sent.find(
				(m) =>
					m.type === 'tool.result' && m.tool_call_id === 'tc_pre_kill_replay',
			),
		).toMatchObject({
			ok: false,
			error: 'killed',
		});

		await ctrl.dispose();
	});

	test('concurrent screen_actions are serialized and late responses cannot roll revision backward', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		await ctrl.setScreenShareMode('do');
		await flush();
		sa.clearLastCapture();

		// Fire two screen_actions concurrently while last_capture is missing
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_conc_1',
			name: 'screen_action',
			args: { action: 'click', x: 10, y: 20 },
		});
		transport.emit({
			type: 'tool.request',
			tool_call_id: 'tc_conc_2',
			name: 'screen_action',
			args: { action: 'click', x: 30, y: 40 },
		});
		await flush();
		await flush();
		await flush();

		// First action recovers once (2 calls), second runs after capture is populated (1 call)
		expect(sa.actionCalls).toHaveLength(3);
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_conc_1',
			),
		).toMatchObject({ ok: true });
		expect(
			transport.sent.find(
				(m) => m.type === 'tool.result' && m.tool_call_id === 'tc_conc_2',
			),
		).toMatchObject({ ok: true });

		// Server-sync cancel adopts exact server revision without jumping +1 ahead,
		// and older server revisions cannot roll it backward.
		transport.emit({ type: 'screen.cancel', revision: 10, reason: 'barge_in' });
		await flush();
		expect(ctrl.state.screenRevision).toBe(10);

		transport.emit({ type: 'screen.cancel', revision: 5, reason: 'stale' });
		await flush();
		expect(ctrl.state.screenRevision).toBe(10);

		await ctrl.dispose();
	});

	test('local fast-path command bumps revision, sends barge_in + LOCAL ACTION EXECUTED context note, and recaptures', async () => {
		const sa = createStatefulScreenAssist();
		const { transport, ctrl } = await startConnectedCall(sa);

		await ctrl.setScreenShareMode('do');
		await flush();
		const revBefore = ctrl.state.screenRevision;
		const capturesBefore = sa.captureCalls.length;

		sa.setNextLocalCommand((curRev) => ({
			matched: true,
			action: {
				kind: 'click',
				element_id: `r${curRev}-e1`,
				label: 'Save',
				x: 140,
				y: 216,
			},
			result: {
				ok: true,
				screen_changed: true,
				revision: curRev + 1,
			},
		}));

		transport.emit({
			type: 'transcript.delta',
			item_id: 'u1',
			role: 'user',
			text: 'Click Save',
			final: true,
		});
		await flush();
		await flush();

		expect(ctrl.state.screenRevision).toBe(revBefore + 1);
		expect(transport.sent.some((m) => m.type === 'barge_in')).toBe(true);
		const ctxNote = transport.sent.find(
			(m) =>
				m.type === 'context.update' &&
				m.messages.some((msg) =>
					msg.text.includes('[LOCAL ACTION EXECUTED] click "Save"'),
				),
		);
		expect(ctxNote).toBeDefined();
		expect(sa.captureCalls.slice(capturesBefore)).toEqual([
			{ trigger: 'post_action', revision: revBefore + 1 },
		]);

		await ctrl.dispose();
	});
});
