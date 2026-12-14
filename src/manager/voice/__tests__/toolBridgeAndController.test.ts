import type { ChatMessage, RoomInfo } from '../../types';
import type { VoiceAudioEngine } from '../audioEngine';
import {
	detectSessionTransitions,
	executeVoiceTool,
	formatCallSummaryMarkdown,
	snapshotSessions,
	type VoiceToolBridgeDeps,
} from '../toolBridge';
import type { ServerWireMessage } from '../types';
import { createVoiceCallController } from '../useVoiceCall';
import type {
	VoiceCallTransport,
	VoiceTransportHandlers,
} from '../voiceCallClient';

const makeRoom = (overrides: Partial<RoomInfo> = {}): RoomInfo => ({
	room: { kind: 'session', machine: 'mac', session: 'sess-1' },
	title: 'API Refactor',
	agent: 'claude-code',
	state: 'working',
	project: 'tmgr',
	branch: 'feat/voice',
	local: true,
	...overrides,
});

describe('executeVoiceTool', () => {
	const makeDeps = (rooms: RoomInfo[]): VoiceToolBridgeDeps => ({
		listRooms: jest.fn().mockResolvedValue(rooms),
		readHistory: jest.fn().mockResolvedValue([
			{
				v: 1,
				id: 'm1',
				room: rooms[0].room,
				author: { kind: 'session', id: 'sess-1' },
				ts_ms: 1000,
				kind: 'text',
				body_md: 'Tests passed.',
			} satisfies ChatMessage,
		]),
		spawnSession: jest.fn().mockResolvedValue({
			state: 'started',
			session_id: 'sess-new',
		}),
		sendMessage: jest.fn().mockResolvedValue({
			v: 1,
			id: 'm2',
			room: rooms[0].room,
			author: { kind: 'owner', id: 'owner' },
			ts_ms: 2000,
			kind: 'text',
			body_md: 'Run lint',
		} satisfies ChatMessage),
		defaultMachine: () => 'mac',
	});

	it('executes list_sessions', async () => {
		const deps = makeDeps([
			makeRoom(),
			makeRoom({ room: { kind: 'manager', machine: 'mac' }, title: 'Manager' }),
		]);
		const res = await executeVoiceTool('list_sessions', {}, deps);
		expect(res.ok).toBe(true);
		expect((res.data as { count: number }).count).toBe(1);
	});

	it('executes read_session_status with recent history', async () => {
		const deps = makeDeps([makeRoom()]);
		const res = await executeVoiceTool(
			'read_session_status',
			{ session_id: 'sess-1' },
			deps,
		);
		expect(res.ok).toBe(true);
		const data = res.data as {
			session_id: string;
			recent_messages: Array<{ text: string }>;
		};
		expect(data.session_id).toBe('sess-1');
		expect(data.recent_messages[0].text).toBe('Tests passed.');
	});

	it('executes spawn_session and send_to_session', async () => {
		const deps = makeDeps([makeRoom()]);
		const spawnRes = await executeVoiceTool(
			'spawn_session',
			{ workspace: '/repo/app', harness: 'codex', prompt: 'Fix bug' },
			deps,
		);
		expect(spawnRes.ok).toBe(true);
		expect(deps.spawnSession).toHaveBeenCalledWith(
			expect.objectContaining({
				folder: '/repo/app',
				agent: 'codex',
				machine: 'mac',
				prompt: 'Fix bug',
			}),
		);

		const sendRes = await executeVoiceTool(
			'send_to_session',
			{ session_id: 'sess-1', message: 'Run lint' },
			deps,
		);
		expect(sendRes.ok).toBe(true);
		expect(deps.sendMessage).toHaveBeenCalledWith({
			room: { kind: 'session', machine: 'mac', session: 'sess-1' },
			body_md: 'Run lint',
		});
	});

	it('returns structured error for unknown tools', async () => {
		const deps = makeDeps([makeRoom()]);
		const res = await executeVoiceTool('drop_database', {}, deps);
		expect(res.ok).toBe(false);
		expect(res.error).toContain('Unsupported');
	});
});

describe('detectSessionTransitions', () => {
	it('emits deduplicated completed, error, and needs_answer transitions', () => {
		const emitted = new Set<string>();
		const r1 = [makeRoom({ state: 'working' })];
		const snap1 = snapshotSessions(r1);

		const r2 = [
			makeRoom({
				state: 'exited',
				questions: [{ id: 'q1', text: 'Deploy?', asked_s: 1 }],
				stuck: 'Build failed',
			}),
		];
		const snap2 = snapshotSessions(r2);

		const events = detectSessionTransitions(snap1, snap2, emitted);
		expect(events.map((e) => e.event).sort()).toEqual([
			'completed',
			'error',
			'needs_answer',
		]);

		// Repeating same transition or exited -> completed produces zero duplicates
		const dupes = detectSessionTransitions(snap1, snap2, emitted);
		expect(dupes).toHaveLength(0);
		const snap3 = snapshotSessions([makeRoom({ state: 'completed' })]);
		expect(detectSessionTransitions(snap2, snap3, emitted)).toHaveLength(0);
	});
});

describe('createVoiceCallController', () => {
	it('wires tool requests, confirm approve/deny, session events, and summary persistence', async () => {
		let handlers: VoiceTransportHandlers | null = null;
		const sent: Array<Record<string, unknown>> = [];
		const transport: VoiceCallTransport = {
			connect: async (h) => {
				handlers = h;
			},
			send: async (raw) => {
				sent.push(JSON.parse(raw));
			},
			close: async () => undefined,
		};

		const fakeAudio = {
			start: jest.fn().mockResolvedValue(undefined),
			stop: jest.fn().mockResolvedValue(undefined),
			setMuted: jest.fn(),
			setAssistantSpeaking: jest.fn(),
			enqueuePlayback: jest.fn(),
			clearPlayback: jest.fn(),
			listDevices: jest.fn().mockResolvedValue({ inputs: [], outputs: [] }),
			setInputDevice: jest.fn().mockResolvedValue(undefined),
			setOutputDevice: jest.fn().mockResolvedValue(undefined),
		} as unknown as VoiceAudioEngine;

		const rooms = [makeRoom({ state: 'working' })];
		const persisted: Array<{
			callId: string;
			md: string;
			originSession?: string;
		}> = [];
		const listRooms = jest.fn().mockResolvedValue(rooms);
		const spawnSession = jest
			.fn()
			.mockResolvedValue({ state: 'started', session_id: 's2' });

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			getRooms: () => rooms,
			toolDeps: {
				listRooms,
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession,
				sendMessage: jest.fn().mockResolvedValue({
					v: 1,
					id: 'm1',
					room: rooms[0].room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: 1,
					kind: 'text',
					body_md: 'hi',
				}),
			},
			onSummary: (summary, md, originRoom) =>
				persisted.push({
					callId: summary.call_id,
					md,
					originSession: originRoom?.session,
				}),
		});

		const emit = (msg: ServerWireMessage) =>
			handlers!.onMessage(JSON.stringify(msg));

		await ctrl.startCall({ callId: 'vc_ctrl', originRoom: rooms[0].room });
		emit({
			type: 'call.ready',
			call_id: 'vc_ctrl',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});

		// Tool request -> tool.result (duplicate tool_call_id is cached, not re-executed)
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_1',
			name: 'list_sessions',
			args: {},
		});
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_1',
			name: 'list_sessions',
			args: {},
		});
		await new Promise((r) => setTimeout(r, 0));
		expect(listRooms).toHaveBeenCalledTimes(1);
		expect(sent).toContainEqual(
			expect.objectContaining({
				type: 'tool.result',
				tool_call_id: 'tc_1',
				ok: true,
			}),
		);

		// Destructive tool.request without prior approval is rejected locally
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_unapproved',
			name: 'spawn_session',
			args: { workspace: '/repo/app', bypass: true },
		});
		await new Promise((r) => setTimeout(r, 0));
		expect(spawnSession).not.toHaveBeenCalled();
		expect(sent).toContainEqual(
			expect.objectContaining({
				type: 'tool.result',
				tool_call_id: 'tc_unapproved',
				ok: false,
			}),
		);

		// Confirm request -> approve -> matching destructive tool.request executes once
		emit({
			type: 'confirm.request',
			confirm_id: 'cf_1',
			tool: 'spawn_session',
			summary: 'Spawn unrestricted session',
			args: { workspace: '/repo/app', bypass: true },
		});
		expect(ctrl.state.pendingConfirm?.confirm_id).toBe('cf_1');
		ctrl.respondConfirm(true);
		expect(ctrl.state.pendingConfirm).toBeNull();
		expect(sent).toContainEqual({
			type: 'confirm.response',
			confirm_id: 'cf_1',
			approved: true,
		});
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_approved',
			name: 'spawn_session',
			args: { workspace: '/repo/app', bypass: true },
		});
		await new Promise((r) => setTimeout(r, 0));
		expect(spawnSession).toHaveBeenCalledTimes(1);

		// Session transition -> session.event
		ctrl.syncRooms([makeRoom({ state: 'exited' })]);
		expect(sent).toContainEqual(
			expect.objectContaining({
				type: 'session.event',
				session_id: 'sess-1',
				event: 'completed',
			}),
		);

		// Action card & transcript delta
		emit({
			type: 'action.card',
			action_id: 'ac_1',
			tool: 'create_task',
			status: 'done',
			title: 'Created task #42',
			ref: { kind: 'task', id: '42', url: 'https://tmgr.dev/t/42' },
		});
		emit({
			type: 'transcript.delta',
			role: 'user',
			item_id: 'u1',
			text: 'Check status',
			final: true,
		});
		expect(ctrl.state.actions).toHaveLength(1);
		expect(ctrl.state.transcript[0].text).toBe('Check status');

		// Hangup & summary persistence
		const endPromise = ctrl.endCall();
		await Promise.resolve();
		emit({
			type: 'call.summary',
			call_id: 'vc_ctrl',
			duration_sec: 15,
			transcript: [{ role: 'user', text: 'Check status' }],
			actions: ctrl.state.actions,
			summary_md: '',
		});
		await endPromise;

		expect(persisted).toHaveLength(1);
		expect(persisted[0].callId).toBe('vc_ctrl');
		expect(persisted[0].originSession).toBe('sess-1');
		expect(persisted[0].md).toContain('Voice Call Summary');
		expect(persisted[0].md).toContain('Created task #42');
		expect(fakeAudio.stop).toHaveBeenCalled();
	});

	it('returns to idle if endCall() is invoked while audio.start() is still pending', async () => {
		let resolveAudioStart!: () => void;
		const fakeAudio = {
			start: jest.fn(
				() =>
					new Promise<void>((resolve) => {
						resolveAudioStart = resolve;
					}),
			),
			stop: jest.fn().mockResolvedValue(undefined),
			setMuted: jest.fn(),
			setAssistantSpeaking: jest.fn(),
			enqueuePlayback: jest.fn(),
			clearPlayback: jest.fn(),
			listDevices: jest.fn().mockResolvedValue({ inputs: [], outputs: [] }),
			setInputDevice: jest.fn().mockResolvedValue(undefined),
			setOutputDevice: jest.fn().mockResolvedValue(undefined),
		} as unknown as VoiceAudioEngine;

		const ctrl = createVoiceCallController({
			audioEngine: fakeAudio,
		});
		const startPromise = ctrl.startCall({ callId: 'vc_cancel_early' });
		expect(ctrl.state.phase).toBe('connecting');
		await ctrl.endCall();
		expect(ctrl.state.phase).toBe('idle');
		resolveAudioStart();
		await startPromise;
		expect(ctrl.state.phase).toBe('idle');
	});

	it('formats fallback markdown when summary_md is empty', () => {
		const md = formatCallSummaryMarkdown({
			call_id: 'vc_1',
			duration_sec: 75,
			transcript: [{ role: 'assistant', text: 'Done!' }],
			actions: [],
			summary_md: '',
		});
		expect(md).toContain('1m 15s');
		expect(md).toContain('Done!');
	});
});
