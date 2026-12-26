import { reactive } from 'vue';
import type { ChatMessage, RoomInfo } from '../../types';
import type { VoiceAudioEngine } from '../audioEngine';
import {
	buildVoiceCallContext,
	detectSessionTransitions,
	executeVoiceTool,
	formatCallSummaryMarkdown,
	snapshotSessions,
	type VoiceToolBridgeDeps,
} from '../toolBridge';
import type { ServerWireMessage, VoiceCallSummary } from '../types';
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
		expect(spawnRes.data).toEqual(
			expect.objectContaining({
				state: 'started',
				session_id: 'sess-new',
				proposal_sent: true,
				note: expect.any(String),
			}),
		);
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

	it('executes post_to_chat with formatted title and markdown', async () => {
		const postToChat = jest.fn();
		const deps = { ...makeDeps([makeRoom()]), postToChat };

		const res = await executeVoiceTool(
			'post_to_chat',
			{ title: 'Release checklist', markdown: '- Run smoke tests' },
			deps,
		);
		expect(res).toEqual({ ok: true, data: { posted: true } });
		expect(postToChat).toHaveBeenCalledWith({
			title: 'Release checklist',
			markdown: '**Release checklist**\n\n- Run smoke tests',
		});

		const emptyRes = await executeVoiceTool('post_to_chat', {}, deps);
		expect(emptyRes.ok).toBe(false);
		expect(emptyRes.error).toContain('markdown');
	});

	it('spawn_session rejects existing session names/IDs, non-paths, and stopped Managers', async () => {
		const sessionRoom = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-1' },
			title: 'API Refactor',
		});
		const stoppedManager = makeRoom({
			room: { kind: 'manager', machine: 'mac' },
			title: 'Manager',
			manager_running: false,
			state: 'stopped',
		});
		const expiredManager = makeRoom({
			room: { kind: 'manager', machine: 'box2' },
			title: 'Manager box2',
			state: 'expired',
		});
		const runningManager = makeRoom({
			room: { kind: 'manager', machine: 'box3' },
			title: 'Manager box3',
			manager_running: true,
			state: 'working',
		});

		const deps = makeDeps([
			sessionRoom,
			stoppedManager,
			expiredManager,
			runningManager,
		]);

		// Matches existing session title
		const byTitle = await executeVoiceTool(
			'spawn_session',
			{ workspace: 'API Refactor', prompt: 'do work' },
			deps,
		);
		expect(byTitle.ok).toBe(false);
		expect(byTitle.error).toContain('send_to_session(session_id="sess-1"');
		expect(deps.spawnSession).not.toHaveBeenCalled();

		// Matches existing session id
		const byId = await executeVoiceTool(
			'spawn_session',
			{ workspace: 'sess-1', prompt: 'do work' },
			deps,
		);
		expect(byId.ok).toBe(false);
		expect(byId.error).toContain('send_to_session(session_id="sess-1"');
		expect(deps.spawnSession).not.toHaveBeenCalled();

		// Non-path workspace
		const nonPath = await executeVoiceTool(
			'spawn_session',
			{ workspace: 'my-project', prompt: 'do work' },
			deps,
		);
		expect(nonPath.ok).toBe(false);
		expect(nonPath.error).toContain('filesystem path');
		expect(deps.spawnSession).not.toHaveBeenCalled();

		// Stopped target Manager (mac via defaultMachine)
		const stoppedRes = await executeVoiceTool(
			'spawn_session',
			{ workspace: '~/projects/app', prompt: 'do work' },
			deps,
		);
		expect(stoppedRes.ok).toBe(false);
		expect(stoppedRes.error).toContain('stopped');
		expect(deps.spawnSession).not.toHaveBeenCalled();

		// Expired target Manager (explicit machine)
		const expiredRes = await executeVoiceTool(
			'spawn_session',
			{ workspace: 'C:\\repo\\app', machine: 'box2', prompt: 'do work' },
			deps,
		);
		expect(expiredRes.ok).toBe(false);
		expect(expiredRes.error).toContain('expired');
		expect(deps.spawnSession).not.toHaveBeenCalled();

		// Running target Manager with proposed result returns proposal_sent + honest note
		(deps.spawnSession as jest.Mock).mockResolvedValueOnce({
			state: 'proposed',
			card_id: 'card-1',
		});
		const proposedRes = await executeVoiceTool(
			'spawn_session',
			{ workspace: '~\\repo\\app', machine: 'box3', prompt: 'do work' },
			deps,
		);
		expect(proposedRes.ok).toBe(true);
		expect(proposedRes.data).toEqual(
			expect.objectContaining({
				state: 'proposed',
				card_id: 'card-1',
				proposal_sent: true,
				note: expect.stringContaining('not running yet'),
			}),
		);
	});

	it('send_to_session resolves empty, "current", "this", and "here" to active session room only', async () => {
		const sessionRoom = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-1' },
		});
		const managerRoom = makeRoom({
			room: { kind: 'manager', machine: 'mac' },
			title: 'Manager',
		});
		const deps = {
			...makeDeps([sessionRoom, managerRoom]),
			activeRoom: () => sessionRoom.room,
		};

		for (const alias of ['', 'current', 'this', 'here', 'CURRENT']) {
			const res = await executeVoiceTool(
				'send_to_session',
				{ session_id: alias, message: `ping ${alias}` },
				deps,
			);
			expect(res.ok).toBe(true);
			expect(res.data).toEqual(
				expect.objectContaining({ sent: true, session_id: 'sess-1' }),
			);
		}
		expect(deps.sendMessage).toHaveBeenCalledTimes(5);

		// Manager active room must NOT resolve "current"
		const mgrDeps = {
			...makeDeps([sessionRoom, managerRoom]),
			activeRoom: () => managerRoom.room,
		};
		const mgrRes = await executeVoiceTool(
			'send_to_session',
			{ session_id: 'current', message: 'hello' },
			mgrDeps,
		);
		expect(mgrRes.ok).toBe(false);
		expect(mgrRes.error).toContain('session_id');
		expect(mgrDeps.sendMessage).not.toHaveBeenCalled();

		// Must NOT fall back to a same-session-id room on a different machine
		const otherMachineRoom = makeRoom({
			room: { kind: 'session', machine: 'other-box', session: 'sess-1' },
			title: 'Other Box Session',
		});
		const crossMachineDeps = {
			...makeDeps([otherMachineRoom]),
			activeRoom: () => sessionRoom.room,
		};
		const crossRes = await executeVoiceTool(
			'send_to_session',
			{ session_id: 'current', message: 'stay on mac' },
			crossMachineDeps,
		);
		expect(crossRes.ok).toBe(true);
		expect(crossMachineDeps.sendMessage).toHaveBeenCalledWith({
			room: { kind: 'session', machine: 'mac', session: 'sess-1' },
			body_md: 'stay on mac',
		});
	});
});

describe('buildVoiceCallContext', () => {
	it('builds room metadata, last 20 decrypted messages truncated to 600 chars, and up to 25 active-first sessions', () => {
		const active = makeRoom({ title: 'API Refactor', state: 'working' });
		const longText = 'x'.repeat(750);
		const messages: ChatMessage[] = [
			{
				v: 1,
				id: 'sys',
				room: active.room,
				author: { kind: 'system', id: 'sys' },
				ts_ms: 1,
				kind: 'text',
				body_md: 'System event',
			},
			...Array.from({ length: 24 }, (_, idx) => ({
				v: 1 as const,
				id: `m-${idx}`,
				room: active.room,
				author:
					idx % 2 === 0
						? ({ kind: 'owner', id: 'owner' } as const)
						: ({ kind: 'session', id: 'sess-1' } as const),
				ts_ms: idx + 10,
				kind: 'text' as const,
				body_md: idx === 23 ? longText : `msg-${idx}`,
			})),
		];

		const exitedRooms = Array.from({ length: 10 }, (_, idx) =>
			makeRoom({
				room: { kind: 'session', machine: 'mac', session: `old-${idx}` },
				title: `Old ${idx}`,
				state: 'exited',
			}),
		);
		const liveRooms = Array.from({ length: 20 }, (_, idx) =>
			makeRoom({
				room: { kind: 'session', machine: 'mac', session: `live-${idx}` },
				title: `Live ${idx}`,
				state: 'working',
			}),
		);

		const managerRoom = makeRoom({
			room: { kind: 'manager', machine: 'mac' },
			title: 'Manager',
			state: 'working',
		});
		const ctx = buildVoiceCallContext({
			activeRoom: active,
			messages,
			rooms: [managerRoom, ...exitedRooms, ...liveRooms],
		});

		expect(ctx?.room_name).toBe('API Refactor');
		expect(ctx?.room_kind).toBe('session');
		expect(ctx?.agent).toBe('claude-code');
		expect(ctx?.status).toBe('working');
		expect(ctx?.recent_messages).toHaveLength(20);
		expect(ctx?.recent_messages?.[0]).toEqual({ role: 'user', text: 'msg-4' });
		expect(ctx?.recent_messages?.[19].role).toBe('assistant');
		expect(ctx?.recent_messages?.[19].text).toHaveLength(600);
		expect(ctx?.sessions).toHaveLength(25);
		expect(ctx?.sessions?.some((s) => s.name === 'Manager')).toBe(false);
		expect(ctx?.sessions?.[0].id).toBe('live-0');
		expect(ctx?.sessions?.[20].id).toBe('old-0');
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

		const wsTransport: VoiceCallTransport = {
			connect: jest.fn().mockResolvedValue(undefined),
			send: jest.fn().mockResolvedValue(undefined),
			close: jest.fn().mockResolvedValue(undefined),
		};

		const ctrl = createVoiceCallController({
			createTransport: () => wsTransport,
			audioEngine: fakeAudio,
		});
		const startPromise = ctrl.startCall({ callId: 'vc_cancel_early' });
		expect(ctrl.state.phase).toBe('connecting');
		await ctrl.endCall();
		expect(ctrl.state.phase).toBe('idle');
		resolveAudioStart();
		await startPromise;
		expect(ctrl.state.phase).toBe('idle');
		expect(fakeAudio.stop).toHaveBeenCalledTimes(2);
	});

	it('formats Dot-style call summary with headline, bullets, actions, next_steps, and highlights', () => {
		const md = formatCallSummaryMarkdown({
			call_id: 'vc_1',
			duration_sec: 75,
			headline: 'Aligned on release rollout.',
			bullets: ['Checked CI status', 'Spawned frontend polish worker'],
			actions: [
				{
					action_id: 'a1',
					tool: 'create_task',
					status: 'done',
					title: 'Created task #88',
					ref: { kind: 'task', id: '88', url: 'https://tmgr.dev/t/88' },
				},
			],
			next_steps: ['Review PR after Codex Gate 2'],
			transcript: [{ role: 'assistant', text: 'Done!' }],
			summary_md: '',
		});
		expect(md).toContain('**Voice Call Summary** · 1m 15s');
		expect(md).toContain('Aligned on release rollout.');
		expect(md).toContain('• Checked CI status');
		expect(md).toContain('✓ **Created task #88** (done)');
		expect(md).toContain('**Next steps**');
		expect(md).toContain('• Review PR after Codex Gate 2');
		expect(md).toContain('• **Assistant:** Done!');
	});

	it('handles post_to_chat and deduplicated live action notes during a call', async () => {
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
		const postedNotes: Array<{ id: string; markdown: string }> = [];
		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			getRooms: () => rooms,
			toolDeps: {
				listRooms: jest.fn().mockResolvedValue(rooms),
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession: jest
					.fn()
					.mockResolvedValue({ state: 'started', session_id: 's_live_1' }),
				sendMessage: jest.fn().mockResolvedValue({
					v: 1,
					id: 'm1',
					room: rooms[0].room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: 1,
					kind: 'text',
					body_md: 'Run tests',
				}),
			},
			onPostNote: ({ id, markdown }) => postedNotes.push({ id, markdown }),
		});

		const emit = (msg: ServerWireMessage) =>
			handlers!.onMessage(JSON.stringify(msg));

		await ctrl.startCall({ callId: 'vc_live', originRoom: rooms[0].room });
		emit({
			type: 'call.ready',
			call_id: 'vc_live',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});

		// post_to_chat client tool
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_post',
			name: 'post_to_chat',
			args: { title: 'Key decision', markdown: 'Ship v2 today.' },
		});
		// spawn_session client tool -> live note
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_spawn',
			name: 'spawn_session',
			args: {
				workspace: '/repo/ui',
				name: 'UI Polish',
				prompt: 'Clean header',
			},
		});
		// send_to_session client tool -> live note
		emit({
			type: 'tool.request',
			tool_call_id: 'tc_send',
			name: 'send_to_session',
			args: { session_id: 'sess-1', message: 'Run tests' },
		});
		await new Promise((r) => setTimeout(r, 0));

		// Server echoes action.card for the same spawned session -> deduplicated
		emit({
			type: 'action.card',
			action_id: 'ac_spawn_dup',
			tool: 'spawn_session',
			status: 'done',
			title: 'Spawned UI Polish',
			ref: { kind: 'session', id: 's_live_1' },
		});
		// Server-side create_task and create_promise -> live notes
		emit({
			type: 'action.card',
			action_id: 'ac_task',
			tool: 'create_task',
			status: 'done',
			title: 'Created task #99',
			ref: { kind: 'task', id: '99' },
		});
		emit({
			type: 'action.card',
			action_id: 'ac_promise',
			tool: 'create_promise',
			status: 'done',
			title: 'Promised Alex logs by 5pm',
			ref: { kind: 'promise', id: 'p_1' },
		});

		expect(sent).toContainEqual({
			type: 'tool.result',
			tool_call_id: 'tc_post',
			ok: true,
			data: { posted: true },
		});
		expect(postedNotes).toHaveLength(5);
		expect(postedNotes[0].markdown).toBe('**Key decision**\n\nShip v2 today.');
		expect(postedNotes[1].markdown).toContain('Spawned UI Polish');
		expect(postedNotes[1].markdown).toContain('session:s_live_1');
		expect(postedNotes[2].markdown).toContain('Sent message to sess-1');
		expect(postedNotes[3].markdown).toContain('Created task #99');
		expect(postedNotes[4].markdown).toContain('Promised Alex logs by 5pm');

		await ctrl.dispose();
	});

	it('deduplicates when server action.card arrives before client tool resolves and ignores stale call messages', async () => {
		const transportHandlers: VoiceTransportHandlers[] = [];
		const makeTransport = (): VoiceCallTransport => ({
			connect: async (h) => {
				transportHandlers.push(h);
			},
			send: async () => undefined,
			close: async () => undefined,
		});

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

		let resolveSpawn!: (v: { state: 'started'; session_id: string }) => void;
		const spawnSession = jest.fn(
			() =>
				new Promise<{ state: 'started'; session_id: string }>((resolve) => {
					resolveSpawn = resolve;
				}),
		);
		const rooms = [makeRoom({ state: 'working' })];
		const postedNotes: Array<{ id: string; markdown: string }> = [];
		const ctrl = createVoiceCallController({
			createTransport: makeTransport,
			audioEngine: fakeAudio,
			getRooms: () => rooms,
			toolDeps: {
				listRooms: jest.fn().mockResolvedValue(rooms),
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession,
				sendMessage: jest.fn(),
			},
			onPostNote: ({ id, markdown }) => postedNotes.push({ id, markdown }),
		});

		await ctrl.startCall({ callId: 'vc_order', originRoom: rooms[0].room });
		const emitCall1 = (msg: ServerWireMessage) =>
			transportHandlers[0].onMessage(JSON.stringify(msg));
		emitCall1({
			type: 'call.ready',
			call_id: 'vc_order',
			provider: 'openai',
			sample_rate: 24000,
			server_time_ms: 1,
		});

		// Client tool starts, server action.card arrives FIRST, then client tool resolves
		emitCall1({
			type: 'tool.request',
			tool_call_id: 'tc_spawn_race',
			name: 'spawn_session',
			args: { workspace: '/repo/ui', name: 'Race Worker', machine: 'mac' },
		});
		await Promise.resolve();
		emitCall1({
			type: 'action.card',
			action_id: 'ac_race',
			tool: 'spawn_session',
			status: 'done',
			title: 'Spawned Race Worker',
			ref: { kind: 'session', id: 's_race_1' },
		});
		resolveSpawn({ state: 'started', session_id: 's_race_1' });
		await new Promise((r) => setTimeout(r, 0));

		expect(postedNotes).toHaveLength(1);
		expect(postedNotes[0].markdown).toContain('Spawned Race Worker');

		// End call -> delayed action.card on old transport is ignored
		await ctrl.dispose();
		emitCall1({
			type: 'action.card',
			action_id: 'ac_stale',
			tool: 'create_task',
			status: 'done',
			title: 'Stale task',
			ref: { kind: 'task', id: '777' },
		});
		expect(postedNotes).toHaveLength(1);
	});

	it('posts separate live notes for two send_to_session calls to the same session and guards delayed connect cancellation and A->B transport isolation', async () => {
		const transports: Array<{
			handlers: VoiceTransportHandlers | null;
			sent: string[];
			closed: boolean;
			resolveConnect: () => void;
		}> = [];
		const makeDelayedTransport = (): VoiceCallTransport => {
			const record = {
				handlers: null as VoiceTransportHandlers | null,
				sent: [] as string[],
				closed: false,
				resolveConnect: (() => undefined) as () => void,
			};
			transports.push(record);
			return {
				connect: (h) =>
					new Promise<void>((resolve) => {
						record.handlers = h;
						record.resolveConnect = resolve;
					}),
				send: async (raw) => {
					record.sent.push(raw);
				},
				close: async () => {
					record.closed = true;
				},
			};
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
		const postedNotes: Array<{ id: string; markdown: string }> = [];
		const ctrl = createVoiceCallController({
			createTransport: makeDelayedTransport,
			audioEngine: fakeAudio,
			getRooms: () => rooms,
			toolDeps: {
				listRooms: jest.fn().mockResolvedValue(rooms),
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession: jest.fn(),
				sendMessage: jest.fn().mockResolvedValue({
					v: 1,
					id: 'm1',
					room: rooms[0].room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: 1,
					kind: 'text',
					body_md: 'ok',
				}),
			},
			onPostNote: ({ id, markdown }) => postedNotes.push({ id, markdown }),
		});

		// Cancel call A while transport.connect() is still pending, start & connect call B FIRST,
		// then resolve call A's delayed connect -> call B must remain completely untouched
		const cancelledStart = ctrl.startCall({ callId: 'vc_cancelled' });
		await new Promise((r) => setTimeout(r, 0));
		await ctrl.endCall();
		expect(ctrl.state.phase).toBe('idle');

		const liveStart = ctrl.startCall({
			callId: 'vc_two_sends',
			originRoom: rooms[0].room,
		});
		await new Promise((r) => setTimeout(r, 0));
		transports[1].resolveConnect();
		await liveStart;

		// Now resolve stale call A's delayed connect while call B is live
		transports[0].resolveConnect();
		await cancelledStart;
		expect(ctrl.state.callId).toBe('vc_two_sends');
		expect(transports[0].closed).toBe(true);
		expect(transports[0].sent).toHaveLength(0);
		expect(transports[1].closed).toBe(false);
		expect(transports[1].sent).toHaveLength(1);

		transports[0].handlers!.onMessage(
			JSON.stringify({
				type: 'action.card',
				action_id: 'ac_from_call_a',
				tool: 'create_task',
				status: 'done',
				title: 'Stale from A',
				ref: { kind: 'task', id: '999' },
			} satisfies ServerWireMessage),
		);
		expect(postedNotes).toHaveLength(0);
		expect(ctrl.state.actions).toHaveLength(0);

		transports[1].handlers!.onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_two_sends',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);
		transports[1].handlers!.onMessage(
			JSON.stringify({
				type: 'tool.request',
				tool_call_id: 'tc_send_1',
				name: 'send_to_session',
				args: { session_id: 'sess-1', message: 'First instruction' },
			} satisfies ServerWireMessage),
		);
		transports[1].handlers!.onMessage(
			JSON.stringify({
				type: 'tool.request',
				tool_call_id: 'tc_send_2',
				name: 'send_to_session',
				args: { session_id: 'sess-1', message: 'Second instruction' },
			} satisfies ServerWireMessage),
		);
		await new Promise((r) => setTimeout(r, 0));

		expect(postedNotes).toHaveLength(2);
		expect(postedNotes[0].markdown).toContain('First instruction');
		expect(postedNotes[1].markdown).toContain('Second instruction');

		// Re-entrant double endCall() is single-flight and still delivers hangup summary
		const p1 = ctrl.endCall();
		const p2 = ctrl.endCall();
		expect(p2).toBe(p1);
		await Promise.resolve();
		transports[1].handlers!.onMessage(
			JSON.stringify({
				type: 'call.summary',
				call_id: 'vc_two_sends',
				duration_sec: 12,
				transcript: [],
				actions: [],
				summary_md: '**Done**',
			} satisfies ServerWireMessage),
		);
		await Promise.all([p1, p2]);
		expect(ctrl.state.phase).toBe('idle');
	});

	it('streams live chat context.update frames for user, assistant, decision, and artifact messages with deduplication and truncation', async () => {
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

		const room = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-1' },
			title: 'API Refactor',
			state: 'working',
		});
		const otherRoom = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-2' },
			title: 'Other',
			state: 'working',
		});

		const messagesByRoom = reactive<Record<string, ChatMessage[]>>({
			'session:mac:sess-1': [
				{
					v: 1,
					id: 'm_pre_call',
					room: room.room,
					author: { kind: 'session', id: 'sess-1' },
					ts_ms: 1000,
					kind: 'text',
					body_md: 'Pre-call message should not be relayed',
				},
				{
					v: 1,
					id: 'm_pre_decision',
					room: room.room,
					author: { kind: 'manager', id: 'mgr' },
					ts_ms: 1050,
					kind: 'decision',
					body_md: '',
					decision: {
						card_id: 'c1',
						permit: {
							session: 'sess-1',
							agent: 'claude',
							tool: 'Bash',
							text: 'Run migrations',
							exp_ms: 99999,
						},
					},
				},
			],
		});

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			getRooms: () => [room, otherRoom],
			getRoomMessages: (r) =>
				messagesByRoom[
					r.kind === 'manager'
						? `manager:${r.machine}`
						: `session:${r.machine}:${r.session ?? ''}`
				] ?? [],
		});

		await ctrl.startCall({ callId: 'vc_relay', originRoom: room.room });

		// Message arriving while still connecting (before call.ready) must be flushed on connect
		messagesByRoom['session:mac:sess-1'].push({
			v: 1,
			id: 'm_during_connecting',
			room: room.room,
			author: { kind: 'session', id: 'sess-1' },
			ts_ms: 1500,
			kind: 'text',
			body_md: 'Arrived while connecting',
		});

		handlers!.onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_relay',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);

		const longReply = 'A'.repeat(900);
		// Reactive update with: equal-timestamp pre-call history prepended before baseline,
		// resolved baseline decision, owner message, voice-call note, system message, and long agent reply
		messagesByRoom['session:mac:sess-1'] = [
			{
				v: 1,
				id: 'm_older_same_ms',
				room: room.room,
				author: { kind: 'session', id: 'sess-1' },
				ts_ms: 1000,
				kind: 'text',
				body_md: 'Equal-timestamp pre-call history from loadOlder',
			},
			messagesByRoom['session:mac:sess-1'][0],
			{
				...messagesByRoom['session:mac:sess-1'][1],
				decision: {
					...messagesByRoom['session:mac:sess-1'][1].decision!,
					closed: 'approved',
				},
			},
			...messagesByRoom['session:mac:sess-1'].slice(2),
			{
				v: 1,
				id: 'm_owner',
				room: room.room,
				author: { kind: 'owner', id: 'owner' },
				ts_ms: 2000,
				kind: 'text',
				body_md: 'Owner typed message',
			},
			{
				v: 1,
				id: 'vc-summary-vc_relay',
				room: room.room,
				author: { kind: 'manager', id: 'voice-call' },
				ts_ms: 2100,
				kind: 'text',
				body_md: '**Voice Call Summary**',
			},
			{
				v: 1,
				id: 'm_sys',
				room: room.room,
				author: { kind: 'system', id: 'sys' },
				ts_ms: 2150,
				kind: 'text',
				body_md: 'System notice',
			},
			{
				v: 1,
				id: 'm_agent_reply',
				room: room.room,
				author: { kind: 'session', id: 'sess-1' },
				ts_ms: 2200,
				kind: 'text',
				body_md: longReply,
			},
		];

		// In-place push (without replacing array reference) also triggers context.update
		messagesByRoom['session:mac:sess-1'].push({
			v: 1,
			id: 'm_pushed_reply',
			room: room.room,
			author: { kind: 'session', id: 'sess-1' },
			ts_ms: 950,
			kind: 'text',
			body_md: 'In-place pushed reply',
		});

		// Re-syncing the same messages via syncRoomMessages and syncRooms must not duplicate
		ctrl.syncRoomMessages(room.room, messagesByRoom['session:mac:sess-1']);
		ctrl.syncRooms([
			{
				...room,
				last: messagesByRoom['session:mac:sess-1'][
					messagesByRoom['session:mac:sess-1'].length - 1
				],
			},
		]);

		// Message in another room must not be relayed
		ctrl.syncRoomMessages(otherRoom.room, [
			{
				v: 1,
				id: 'm_other_room',
				room: otherRoom.room,
				author: { kind: 'session', id: 'sess-2' },
				ts_ms: 2300,
				kind: 'text',
				body_md: 'Other room reply',
			},
		]);

		await new Promise((r) => setTimeout(r, 0));

		// Must NOT send unsolicited session.event for chat messages
		expect(sent.filter((m) => m.type === 'session.event')).toHaveLength(0);

		const contextUpdates = sent.filter((m) => m.type === 'context.update');
		const allMessages = contextUpdates.flatMap(
			(u) =>
				(u.messages as Array<{
					id?: string;
					role: string;
					text: string;
					ts_ms?: number;
				}>) ?? [],
		);
		expect(allMessages.map((m) => m.id)).toEqual([
			'm_during_connecting',
			'm_pre_decision',
			'm_owner',
			'm_agent_reply',
			'm_pushed_reply',
		]);
		expect(allMessages[0]).toMatchObject({
			id: 'm_during_connecting',
			role: 'assistant',
			text: 'Arrived while connecting',
		});
		expect(allMessages[1]).toMatchObject({
			id: 'm_pre_decision',
			role: 'decision',
		});
		expect(allMessages[1].text).toContain('Run migrations');
		expect(allMessages[1].text).toContain('status: approved');
		expect(allMessages[2]).toMatchObject({
			id: 'm_owner',
			role: 'user',
			text: 'Owner typed message',
		});
		expect(allMessages[3]).toMatchObject({
			id: 'm_agent_reply',
			role: 'assistant',
			text: `${'A'.repeat(599)}…`,
		});
		expect(allMessages[4]).toMatchObject({
			id: 'm_pushed_reply',
			role: 'assistant',
			text: 'In-place pushed reply',
		});

		await ctrl.dispose();
	});

	it('writes a local recap to chat on hangup timeout, disconnect, or unmount only when >= 1 real spoken turn occurred and never double-posts', async () => {
		const transportHandlers: VoiceTransportHandlers[] = [];
		const makeTransport = (): VoiceCallTransport => ({
			connect: async (h) => {
				transportHandlers.push(h);
			},
			send: async () => undefined,
			close: async () => undefined,
		});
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

		const room = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-recap' },
			title: 'Recap Room',
		});
		const summaries: Array<{ callId: string; md: string }> = [];
		const ctrl = createVoiceCallController({
			createTransport: makeTransport,
			audioEngine: fakeAudio,
			getRooms: () => [room],
			onSummary: (summary, md) =>
				summaries.push({ callId: summary.call_id, md }),
		});

		// Call 1: 0 spoken turns and 0 actions -> empty server call.summary is suppressed
		await ctrl.startCall({ callId: 'vc_empty', originRoom: room.room });
		transportHandlers[0].onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_empty',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);
		transportHandlers[0].onMessage(
			JSON.stringify({
				type: 'call.summary',
				call_id: 'vc_empty',
				duration_sec: 2,
				transcript: [],
				actions: [],
				summary_md: '### Voice check-in in Recap Room',
			} satisfies ServerWireMessage),
		);
		await ctrl.endCall();
		expect(summaries).toHaveLength(0);

		// Call 2: spoken turns collected, then unmount (dispose) without server call.summary -> local recap written once
		await ctrl.startCall({ callId: 'vc_local_recap', originRoom: room.room });
		transportHandlers[1].onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_local_recap',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);
		transportHandlers[1].onMessage(
			JSON.stringify({
				type: 'transcript.delta',
				role: 'user',
				item_id: 'u1',
				text: 'Deploy after tests pass',
				final: true,
			} satisfies ServerWireMessage),
		);
		transportHandlers[1].onMessage(
			JSON.stringify({
				type: 'transcript.delta',
				role: 'assistant',
				item_id: 'a1',
				text: 'Got it, waiting for green CI.',
				final: true,
			} satisfies ServerWireMessage),
		);

		await ctrl.dispose();
		// Second dispose or late call.summary must NOT double-post
		await ctrl.dispose();
		expect(summaries).toHaveLength(1);
		expect(summaries[0].callId).toBe('vc_local_recap');
		expect(summaries[0].md).toContain('Deploy after tests pass');
		expect(summaries[0].md).toContain('Got it, waiting for green CI.');
	});

	it('send_to_session "current" inside controller always resolves to active call originRoom, ignoring injected toolDeps.activeRoom', async () => {
		let handlers: VoiceTransportHandlers | null = null;
		const transport: VoiceCallTransport = {
			connect: async (h) => {
				handlers = h;
			},
			send: async () => undefined,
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

		const callRoom = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-call' },
			title: 'Call Room',
		});
		const uiRoom = makeRoom({
			room: { kind: 'session', machine: 'mac', session: 'sess-ui' },
			title: 'UI Room',
		});
		const sendMessage = jest.fn().mockResolvedValue({
			v: 1,
			id: 'm_1',
			room: callRoom.room,
			author: { kind: 'owner', id: 'owner' },
			ts_ms: 1,
			kind: 'text',
			body_md: 'hi',
		});

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			getRooms: () => [callRoom, uiRoom],
			toolDeps: {
				listRooms: jest.fn().mockResolvedValue([callRoom, uiRoom]),
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession: jest.fn(),
				sendMessage,
				activeRoom: () => uiRoom.room,
			},
		});

		await ctrl.startCall({ callId: 'vc_origin', originRoom: callRoom.room });
		handlers!.onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_origin',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);
		handlers!.onMessage(
			JSON.stringify({
				type: 'tool.request',
				tool_call_id: 'tc_cur',
				name: 'send_to_session',
				args: { session_id: 'current', message: 'Check status' },
			} satisfies ServerWireMessage),
		);
		await new Promise((r) => setTimeout(r, 0));

		expect(sendMessage).toHaveBeenCalledWith({
			room: callRoom.room,
			body_md: 'Check status',
		});
		await ctrl.dispose();
	});

	it('queues pendingConfirms FIFO and excludes revision from stableArgsKey approval matching', async () => {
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
		const executeAction = jest
			.fn()
			.mockResolvedValue({ ok: true, screen_changed: true, revision: 5 });
		const screenAssist = {
			setMode: jest
				.fn()
				.mockResolvedValue({ mode: 'do', revision: 4, killed: false }),
			captureFrame: jest.fn().mockRejectedValue(new Error('screen_share_off')),
			highlight: jest.fn(),
			executeAction,
			cancel: jest
				.fn()
				.mockResolvedValue({ mode: 'do', revision: 5, killed: false }),
			kill: jest
				.fn()
				.mockResolvedValue({ mode: 'off', revision: 6, killed: true }),
			tryLocalCommand: jest.fn().mockResolvedValue({ matched: false }),
			onKilled: jest.fn().mockResolvedValue(() => undefined),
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

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			screenAssist,
		});
		await ctrl.startCall({ callId: 'vc_fifo' });
		expect(fakeAudio.setMuted).toHaveBeenCalledWith(false);
		handlers!.onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_fifo',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);
		await ctrl.setScreenShareMode('do');

		// Two confirmations arrive back-to-back -> FIFO queue, never overwrite
		handlers!.onMessage(
			JSON.stringify({
				type: 'confirm.request',
				confirm_id: 'cf_a',
				tool: 'screen_action',
				summary: 'Type hello',
				args: { action: 'type', text: 'hello', destructive: true },
			} satisfies ServerWireMessage),
		);
		handlers!.onMessage(
			JSON.stringify({
				type: 'confirm.request',
				confirm_id: 'cf_b',
				tool: 'spawn_session',
				summary: 'Spawn second',
				args: { workspace: '/tmp/b', bypass: true },
			} satisfies ServerWireMessage),
		);
		expect(ctrl.state.pendingConfirm?.confirm_id).toBe('cf_a');
		ctrl.respondConfirm(true);
		expect(ctrl.state.pendingConfirm?.confirm_id).toBe('cf_b');
		ctrl.respondConfirm(false);
		expect(ctrl.state.pendingConfirm).toBeNull();

		// Tool request arrives with revision attached -> still matches approved key!
		handlers!.onMessage(
			JSON.stringify({
				type: 'tool.request',
				tool_call_id: 'tc_sa_rev',
				name: 'screen_action',
				args: { action: 'type', text: 'hello', destructive: true, revision: 4 },
			} satisfies ServerWireMessage),
		);
		await new Promise((r) => setTimeout(r, 0));
		expect(executeAction).toHaveBeenCalledTimes(1);
		expect(sent).toContainEqual(
			expect.objectContaining({
				type: 'tool.result',
				tool_call_id: 'tc_sa_rev',
				ok: true,
			}),
		);
		await ctrl.dispose();
	});

	it('preserves duration, resyncs mute + screen.mode across reconnect, merges transcripts by item_id, and emits recap on hangup during reconnecting', async () => {
		jest.useFakeTimers();
		try {
			const transports: Array<{
				handlers: VoiceTransportHandlers | null;
				sent: Array<Record<string, unknown>>;
			}> = [];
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
			const screenAssist = {
				setMode: jest
					.fn()
					.mockResolvedValue({ mode: 'show_me', revision: 2, killed: false }),
				captureFrame: jest
					.fn()
					.mockRejectedValue(new Error('screen_share_off')),
				highlight: jest.fn(),
				executeAction: jest.fn(),
				cancel: jest.fn(),
				kill: jest.fn(),
				tryLocalCommand: jest.fn(),
				onKilled: jest.fn().mockResolvedValue(() => undefined),
			};
			const summaries: VoiceCallSummary[] = [];

			const ctrl = createVoiceCallController({
				createTransport: () => {
					const rec: {
						handlers: VoiceTransportHandlers | null;
						sent: Array<Record<string, unknown>>;
					} = { handlers: null, sent: [] };
					transports.push(rec);
					return {
						connect: async (h) => {
							rec.handlers = h;
						},
						send: async (raw) => {
							rec.sent.push(JSON.parse(raw));
						},
						close: async () => undefined,
					};
				},
				audioEngine: fakeAudio,
				screenAssist,
				onSummary: (s) => summaries.push(s),
			});

			await ctrl.startCall({ callId: 'vc_rec' });
			transports[0].handlers!.onMessage(
				JSON.stringify({
					type: 'call.ready',
					call_id: 'vc_rec',
					provider: 'openai',
					sample_rate: 24000,
					server_time_ms: 1,
				} satisfies ServerWireMessage),
			);
			await ctrl.setScreenShareMode('show_me');
			ctrl.toggleMute();
			transports[0].handlers!.onMessage(
				JSON.stringify({
					type: 'transcript.delta',
					role: 'user',
					item_id: 'u_before',
					text: 'Before drop',
					final: true,
				} satisfies ServerWireMessage),
			);

			jest.advanceTimersByTime(5000);
			expect(ctrl.state.durationSec).toBeGreaterThanOrEqual(5);

			// Drop -> reconnect
			transports[0].handlers!.onClose({ error: 'blip' });
			expect(ctrl.state.phase).toBe('reconnecting');
			await jest.advanceTimersByTimeAsync(500);
			expect(transports).toHaveLength(2);

			transports[1].handlers!.onMessage(
				JSON.stringify({
					type: 'call.ready',
					call_id: 'vc_rec_2',
					provider: 'openai',
					sample_rate: 24000,
					server_time_ms: 2,
				} satisfies ServerWireMessage),
			);
			expect(ctrl.state.durationSec).toBeGreaterThanOrEqual(5);
			expect(transports[1].sent).toContainEqual({ type: 'mute', muted: true });
			expect(transports[1].sent).toContainEqual({
				type: 'screen.mode',
				mode: 'show_me',
				revision: 2,
			});

			// Drop again -> hang up during reconnecting -> recap must still be emitted!
			transports[1].handlers!.onClose({ error: 'blip2' });
			expect(ctrl.state.phase).toBe('reconnecting');
			await ctrl.endCall();
			expect(summaries).toHaveLength(1);
			expect(summaries[0].transcript).toContainEqual({
				role: 'user',
				text: 'Before drop',
			});
		} finally {
			jest.useRealTimers();
		}
	});

	it('updates relayed room messages when same message ID completes and triggers session.event on delegated send_to_session reply', async () => {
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

		const room1 = makeRoom({ state: 'working' });
		const room2 = makeRoom({
			room: { kind: 'session', machine: 'mac-1', session: 'sess-2' },
			title: 'Backend',
			state: 'working',
		});

		const ctrl = createVoiceCallController({
			createTransport: () => transport,
			audioEngine: fakeAudio,
			getRooms: () => [room1, room2],
			toolDeps: {
				listRooms: jest.fn().mockResolvedValue([room1, room2]),
				readHistory: jest.fn().mockResolvedValue([]),
				spawnSession: jest.fn(),
				sendMessage: jest.fn().mockResolvedValue({
					v: 1,
					id: 'm_sent',
					room: room2.room,
					author: { kind: 'owner', id: 'owner' },
					ts_ms: 10,
					kind: 'text',
					body_md: 'Run tests',
				}),
			},
		});

		await ctrl.startCall({ callId: 'vc_relay_upd', originRoom: room1.room });
		handlers!.onMessage(
			JSON.stringify({
				type: 'call.ready',
				call_id: 'vc_relay_upd',
				provider: 'openai',
				sample_rate: 24000,
				server_time_ms: 1,
			} satisfies ServerWireMessage),
		);

		// Same message ID updates from streaming partial -> final complete text
		ctrl.syncRoomMessages(room1.room, [
			{
				v: 1,
				id: 'msg_stream_1',
				room: room1.room,
				author: { kind: 'session', id: 'claude' },
				ts_ms: 100,
				kind: 'text',
				body_md: 'Working...',
			},
		]);
		ctrl.syncRoomMessages(room1.room, [
			{
				v: 1,
				id: 'msg_stream_1',
				room: room1.room,
				author: { kind: 'session', id: 'claude' },
				ts_ms: 101,
				kind: 'text',
				body_md: 'All 42 tests passed!',
			},
		]);
		await new Promise((r) => setTimeout(r, 0));
		const ctxUpdates = sent.filter((m) => m.type === 'context.update');
		expect(ctxUpdates).toHaveLength(2);
		expect(JSON.stringify(ctxUpdates[1])).toContain('All 42 tests passed!');

		// Delegated send_to_session -> reply in room2 triggers session.event read-back
		handlers!.onMessage(
			JSON.stringify({
				type: 'tool.request',
				tool_call_id: 'tc_del_1',
				name: 'send_to_session',
				args: { session_id: 'sess-2', message: 'Run tests' },
			} satisfies ServerWireMessage),
		);
		await new Promise((r) => setTimeout(r, 0));

		ctrl.syncRooms([
			room1,
			{
				...room2,
				state: 'idle',
				last: {
					v: 1,
					id: 'm_reply_2',
					room: room2.room,
					author: { kind: 'session', id: 'codex' },
					ts_ms: 200,
					kind: 'text',
					body_md: 'Backend tests are green',
				},
			},
		]);
		expect(sent).toContainEqual(
			expect.objectContaining({
				type: 'session.event',
				session_id: 'sess-2',
				event: 'completed',
				summary: 'Backend tests are green',
			}),
		);

		await ctrl.dispose();
	});
});
