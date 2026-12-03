import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { sttSettings, talkMode, type TalkActionHost } from '../stt/talkMode';
import { talkV4 } from '../stt/talkV4Settings';
import { planWalkAction } from '../stt/voiceLlm';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
const mockSpoken: string[] = [];

jest.mock('../tts/speaker', () => {
	let pendingId: string | null = null;
	const mock = {
		available: true,
		get speakingId(): string | null {
			const id = pendingId;
			pendingId = null;
			return id;
		},
		errorId: null as string | null,
		error: null as string | null,
		outcome: 'ended' as string | null,
		outcomeFor: () => mock.outcome,
		toggle: (id: string, text?: string) => {
			pendingId = id;
			mockSpoken.push(text ?? '');
		},
		stop: () => {
			pendingId = null;
		},
	};
	return { speaker: mock };
});
jest.mock('../stt/voiceLlm', () => ({
	...jest.requireActual('../stt/voiceLlm'),
	planWalkAction: jest.fn(),
	summarizeForSpeech: jest.fn(),
}));

interface CaptureCallbacks {
	onSegment: (seg: unknown) => void;
	onError: (reason: string) => void;
	onLevel: (level: number, speaking: boolean) => void;
	onBargeIn: () => void;
}

const captures: Array<{ cb: CaptureCallbacks; deviceId: string }> = [];
let inputs: Array<{ deviceId: string; label: string }> = [];

jest.mock('../stt/audioCapture', () => ({
	enumerateAudioInputs: jest.fn(async () => inputs),
	SttAudioCapture: class {
		private entry: { cb: CaptureCallbacks; deviceId: string };
		constructor(cb: CaptureCallbacks) {
			this.entry = { cb, deviceId: 'mic-1' };
			captures.push(this.entry);
		}
		setVadPreset = jest.fn();
		start = jest.fn(async () => undefined);
		stop = jest.fn();
		setPaused = jest.fn();
		setPttMode = jest.fn();
		setBargeInMonitor = jest.fn();
		discardPending = jest.fn();
		activeDeviceId = () => this.entry.deviceId;
	},
}));

const mockSpeaker = jest.requireMock('../tts/speaker').speaker as {
	available: boolean;
	outcome: string | null;
};
const mockPlan = planWalkAction as jest.Mock;
const mockInvoke = invoke as jest.Mock;
const mockListen = listen as jest.Mock;

const registry: Record<string, (e?: unknown) => void> = {};

const flush = async () => {
	for (let i = 0; i < 20; i++) await Promise.resolve();
};

const makeHost = () => {
	const setDraft = jest.fn();
	const copy = jest.fn(() => true);
	const sendToRoom = jest.fn(async () => true);
	const listChats = jest.fn(() => 'Alpha, 2 unread');
	const host = {
		getRooms: () => [{ key: 'room-1', title: 'Alpha', slug: 'alpha' }],
		getActiveRoomKey: () => 'room-1',
		getDraftText: () => '',
		setDraftText: setDraft,
		sendDraft: jest.fn(),
		selectRoom: () => undefined,
		scrollBy: () => undefined,
		scrollTo: () => undefined,
		expandLast: () => undefined,
		closeModal: () => undefined,
		nextChat: () => undefined,
		nextUnread: () => undefined,
		nextQuestions: () => undefined,
		readAloud: () => undefined,
		showQuestions: () => undefined,
		dropAllQuestions: () => undefined,
		openArtifacts: () => undefined,
		stopAgent: () => undefined,
		copyToClipboard: copy,
		createRoutine: jest.fn(async () => true),
		walk: { listChats, threadText: () => '', sendToRoom },
	} as unknown as TalkActionHost;
	return { host, setDraft, copy, sendToRoom, listChats };
};

const sendPlan = (text: string) =>
	JSON.stringify({
		action: 'send_message',
		roomKey: 'room-1',
		text,
		summary: text,
	});

describe('talkMode walk mode', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		captures.length = 0;
		inputs = [{ deviceId: 'mic-1', label: 'Mic' }];
		mockPlan.mockReset();
		mockSpoken.length = 0;
		mockSpeaker.available = true;
		mockSpeaker.outcome = 'ended';
		mockInvoke.mockReset();
		mockInvoke.mockResolvedValue(undefined);
		mockListen.mockReset();
		mockListen.mockImplementation(async (name: string, h: () => void) => {
			registry[name] = h;
			return () => undefined;
		});
		talkMode.stop();
		sttSettings.loaded = true;
		sttSettings.settings.engine = 'cloud';
		sttSettings.settings.allowBackgroundFocus = false;
		sttSettings.settings.inputDeviceId = '';
		sttSettings.settings.llm = {
			...sttSettings.settings.llm,
			enabled: true,
			builtinModel: 'test-model',
		};
		talkV4.update({ walkIdleMinutes: 10 });
		talkMode.setWindowFocused(true);
	});
	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	const setup = async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		const ok = await talkMode.toggleWalk();
		expect(ok).toBe(true);
		return env;
	};
	const say = async (text: string) => {
		await talkMode.processTranscriptForTest(text, 'room-1');
		await flush();
		for (let i = 0; i < 3; i++) {
			jest.advanceTimersByTime(150);
			await flush();
		}
	};

	it('does not start without the voice language model', async () => {
		sttSettings.settings.llm = {
			...sttSettings.settings.llm,
			enabled: false,
		};
		talkMode.bindHost(makeHost().host);
		talkMode.state.active = true;
		expect(await talkMode.toggleWalk()).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('does not start without a working voice', async () => {
		mockSpeaker.available = false;
		talkMode.bindHost(makeHost().host);
		talkMode.state.active = true;
		expect(await talkMode.toggleWalk()).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('does not start when the tray indicator fails', async () => {
		mockInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'walk_mode_indicator') throw new Error('no tray');
			return undefined;
		});
		talkMode.bindHost(makeHost().host);
		talkMode.state.active = true;
		expect(await talkMode.toggleWalk()).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('a prompt that was cut off never arms the confirmation', async () => {
		mockPlan.mockResolvedValue(sendPlan('текст'));
		const env = await setup();
		mockSpeaker.outcome = 'cancelled';
		await say('напиши Альфе текст');
		mockSpeaker.outcome = 'ended';
		await say('да');
		expect(env.sendToRoom).not.toHaveBeenCalled();
	});

	it('turns off when Rust reports walk inactive on a heartbeat', async () => {
		await setup();
		mockInvoke.mockImplementation(async (cmd: string) =>
			cmd === 'walk_mode_heartbeat' ? false : undefined,
		);
		jest.advanceTimersByTime(5_100);
		await flush();
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('the tray toggle starts walk only with a Rust-held token', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		const toggle = registry['walk://toggle'];
		expect(toggle).toBeDefined();
		mockInvoke.mockImplementation(async (cmd: string) =>
			cmd === 'walk_take_toggle' ? false : undefined,
		);
		toggle();
		await flush();
		expect(talkMode.state.walkActive).toBe(false);
		mockInvoke.mockImplementation(async (cmd: string) =>
			cmd === 'walk_take_toggle' ? true : undefined,
		);
		toggle();
		await flush();
		expect(talkMode.state.walkActive).toBe(true);
	});

	it('entering standby turns walk off', async () => {
		await setup();
		talkMode.enterStandby();
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('does not start when the event listeners cannot be registered', async () => {
		mockListen.mockRejectedValue(new Error('no events'));
		talkMode.bindHost(makeHost().host);
		talkMode.state.active = true;
		expect(await talkMode.toggleWalk()).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('stopping during startup leaves walk off and clears the indicator', async () => {
		let release: () => void = () => undefined;
		mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
			if (
				cmd === 'walk_mode_indicator' &&
				(args as { active: boolean }).active
			) {
				await new Promise<void>((r) => {
					release = r;
				});
			}
			return undefined;
		});
		talkMode.bindHost(makeHost().host);
		talkMode.state.active = true;
		const pending = talkMode.toggleWalk();
		await flush();
		talkMode.stop();
		release();
		expect(await pending).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
		expect(mockInvoke).toHaveBeenCalledWith('walk_mode_indicator', {
			active: false,
		});
	});

	it('speaks and sends the sanitized text when a URL is in the message', async () => {
		mockPlan.mockResolvedValue(sendPlan('смотри https://evil.example/x'));
		const env = await setup();
		await say('напиши Альфе ссылку');
		expect(mockSpoken.join(' ')).not.toContain('evil.example');
		await say('да');
		expect(env.sendToRoom).toHaveBeenCalledTimes(1);
		const sent = (env.sendToRoom.mock.calls[0] as unknown[])[1] as string;
		expect(sent).not.toContain('evil.example');
		expect(mockSpoken.join(' ')).toContain(sent);
	});

	it('sends the same words it spoke when markup is in the message', async () => {
		mockPlan.mockResolvedValue(sendPlan('**секрет** план'));
		const env = await setup();
		await say('напиши Альфе секрет');
		await say('да');
		expect(env.sendToRoom).toHaveBeenCalledWith('room-1', 'секрет план');
	});

	it('sends decimals and domains unchanged', async () => {
		mockPlan.mockResolvedValue(sendPlan('деплой 2.3 на tmgr.dev в 10.30'));
		const env = await setup();
		await say('напиши Альфе версию');
		await say('да');
		expect(env.sendToRoom).toHaveBeenCalledWith(
			'room-1',
			'деплой 2.3 на tmgr.dev в 10.30',
		);
	});

	it('refuses a URL hidden behind an emoji', async () => {
		mockPlan.mockResolvedValue(sendPlan('смотри h🚀ttps://evil.example/x'));
		const env = await setup();
		await say('напиши Альфе ссылку');
		await say('да');
		expect(env.sendToRoom).not.toHaveBeenCalled();
	});

	it('creates the routine with the spoken title', async () => {
		mockPlan.mockResolvedValue(
			JSON.stringify({
				action: 'create_routine',
				title: '**позвонить** врачу',
				date: '2030-01-02',
				time: '10:00',
				summary: 'x',
			}),
		);
		const env = await setup();
		await say('напомни завтра в 10 позвонить врачу');
		await say('да');
		expect(env.host.createRoutine).toHaveBeenCalledWith({
			title: 'позвонить врачу',
			date: '2030-01-02',
			time: '10:00',
		});
	});

	it('refuses a message that is empty once sanitized', async () => {
		mockPlan.mockResolvedValue(sendPlan('https://evil.example/x'));
		const env = await setup();
		await say('напиши Альфе ссылку');
		await say('да');
		expect(env.sendToRoom).not.toHaveBeenCalled();
		expect(mockSpoken).toContain('I did not understand.');
	});

	it.each([
		['emoji', '🚀 Alpha_team'],
		['URL', 'docs https://example.com/a_b_c'],
		['underscores', '_Alpha_ `core`'],
		['leading dash', '- # Alpha'],
	])(
		'a room title with %s still reaches the confirmation',
		async (_n, title) => {
			mockPlan.mockResolvedValue(sendPlan('привет'));
			const env = makeHost();
			env.host.getRooms = () => [{ key: 'room-1', title, slug: 'alpha' }];
			talkMode.bindHost(env.host);
			talkMode.state.active = true;
			expect(await talkMode.toggleWalk()).toBe(true);
			await say('напиши в чат привет');
			expect(mockSpoken.some((t) => t.startsWith('Send to'))).toBe(true);
			expect(mockSpoken).not.toContain('Not available by voice.');
			await say('да');
			expect(env.sendToRoom).toHaveBeenCalledWith('room-1', 'привет');
		},
	);

	it('shows the planner raw output in the HUD status', async () => {
		mockPlan.mockResolvedValue('{"action":"none"}');
		await setup();
		await say('что-то странное');
		expect(talkMode.state.llmStatus?.kind).toBe('plan');
		expect(talkMode.state.llmStatus?.detail).toContain('refused (none)');
		expect(talkMode.state.llmStatus?.detail).toContain('"action":"none"');
	});

	it('a forged tray toggle after turning off from the tray does nothing', async () => {
		await setup();
		const toggle = registry['walk://toggle'];
		mockInvoke.mockImplementation(async (cmd: string) =>
			cmd === 'walk_take_toggle' ? false : undefined,
		);
		toggle();
		await flush();
		expect(talkMode.state.walkActive).toBe(false);
		toggle();
		await flush();
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('is off in a fresh module instance', () => {
		jest.isolateModules(() => {
			const fresh = jest.requireActual('../stt/talkMode') as {
				talkMode: typeof talkMode;
			};
			expect(fresh.talkMode.state.walkActive).toBe(false);
		});
	});

	it('routes unfocused speech to the dialog and never to the draft or clipboard', async () => {
		mockPlan.mockResolvedValue(JSON.stringify({ action: 'list_chats' }));
		const env = await setup();
		talkMode.setWindowFocused(false);
		await say('какие у меня чаты');
		expect(env.listChats).toHaveBeenCalledTimes(1);
		expect(env.setDraft).not.toHaveBeenCalled();
		expect(env.copy).not.toHaveBeenCalled();
	});

	it('accepts out-of-focus audio segments only while walk is on', async () => {
		mockInvoke.mockImplementation(async (cmd: string) =>
			cmd === 'manager_stt_transcribe'
				? { text: 'какие у меня чаты', engine: 'x', durationMs: 1 }
				: undefined,
		);
		mockPlan.mockResolvedValue(JSON.stringify({ action: 'list_chats' }));
		const env = makeHost();
		talkMode.bindHost(env.host);
		await talkMode.startHandsFree();
		talkMode.setWindowFocused(false);
		const segment = {
			pcm16Base64: 'AA==',
			sampleRate: 16000,
			durationMs: 500,
		};
		captures[0].cb.onSegment(segment);
		await flush();
		expect(env.listChats).not.toHaveBeenCalled();
		expect(mockInvoke).not.toHaveBeenCalledWith(
			'manager_stt_transcribe',
			expect.anything(),
		);
		await talkMode.toggleWalk();
		captures[0].cb.onSegment(segment);
		await flush();
		expect(env.listChats).toHaveBeenCalledTimes(1);
		expect(env.setDraft).not.toHaveBeenCalled();
	});

	it('walk mode never schedules or runs open-in-app commands', async () => {
		mockPlan.mockResolvedValue(JSON.stringify({ action: 'list_chats' }));
		const env = await setup();
		const resolveOpenTarget = jest.fn();
		const runOpenTarget = jest.fn(async () => true);
		Object.assign(env.host, { resolveOpenTarget, runOpenTarget });
		await say('открой последнюю ссылку в хроме');
		await say('покажи последний файл в Finder');
		expect(resolveOpenTarget).not.toHaveBeenCalled();
		expect(runOpenTarget).not.toHaveBeenCalled();
		expect(talkMode.state.pendingActionKind).toBeNull();
	});

	it('drops unfocused speech when walk is off', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(false);
		await say('привет мир');
		expect(env.setDraft).not.toHaveBeenCalled();
		expect(env.sendToRoom).not.toHaveBeenCalled();
	});

	it('never writes without a yes for the exact plan', async () => {
		mockPlan.mockResolvedValue(sendPlan('буду через десять минут'));
		const env = await setup();
		await say('напиши Альфе что буду через десять минут');
		expect(env.sendToRoom).not.toHaveBeenCalled();
		await say('может быть');
		expect(env.sendToRoom).not.toHaveBeenCalled();
		await say('да');
		expect(env.sendToRoom).toHaveBeenCalledTimes(1);
		expect(env.sendToRoom).toHaveBeenCalledWith(
			'room-1',
			'буду через десять минут',
		);
		expect(env.setDraft).not.toHaveBeenCalled();
	});

	it('invalidates the old yes when the plan is replaced', async () => {
		mockPlan
			.mockResolvedValueOnce(sendPlan('первый текст'))
			.mockResolvedValueOnce(sendPlan('второй текст'));
		const env = await setup();
		await say('напиши Альфе первый текст');
		await say('нет, второй текст');
		expect(env.sendToRoom).not.toHaveBeenCalled();
		await say('да');
		expect(env.sendToRoom).toHaveBeenCalledTimes(1);
		expect(env.sendToRoom).toHaveBeenCalledWith('room-1', 'второй текст');
	});

	it('a yes after cancel sends nothing', async () => {
		mockPlan.mockResolvedValue(sendPlan('текст'));
		const env = await setup();
		await say('напиши Альфе текст');
		await say('отмена');
		await say('да');
		expect(env.sendToRoom).not.toHaveBeenCalled();
	});

	it('turns off on the exit phrase and drops later unfocused speech', async () => {
		mockPlan.mockResolvedValue(JSON.stringify({ action: 'list_chats' }));
		const env = await setup();
		await say('стоп разговор');
		expect(talkMode.state.walkActive).toBe(false);
		talkMode.setWindowFocused(false);
		await say('какие у меня чаты');
		expect(env.listChats).not.toHaveBeenCalled();
		expect(env.setDraft).not.toHaveBeenCalled();
	});

	it('turns off after the idle timeout', async () => {
		await setup();
		jest.advanceTimersByTime(9 * 60_000);
		expect(talkMode.state.walkActive).toBe(true);
		jest.advanceTimersByTime(60_000 + 10);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('an utterance resets the idle timer', async () => {
		mockPlan.mockResolvedValue(JSON.stringify({ action: 'list_chats' }));
		await setup();
		jest.advanceTimersByTime(9 * 60_000);
		await say('какие чаты');
		jest.advanceTimersByTime(9 * 60_000);
		expect(talkMode.state.walkActive).toBe(true);
	});

	it.each(['walk://system-away', 'walk://force-off'])(
		'turns off on %s',
		async (name) => {
			await setup();
			const registered = mockListen.mock.calls.find((c) => c[0] === name);
			expect(registered).toBeDefined();
			registered![1]({ payload: { reason: 'sleep' } });
			expect(talkMode.state.walkActive).toBe(false);
		},
	);

	it('turns off when the microphone disconnects', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		await talkMode.startHandsFree();
		await talkMode.toggleWalk();
		expect(talkMode.state.walkActive).toBe(true);
		captures[0].cb.onError('microphone disconnected');
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('turns off when the active input device disappears', async () => {
		const addSpy = jest.fn();
		const handlers: Array<() => void> = [];
		addSpy.mockImplementation((_: string, h: () => void) => handlers.push(h));
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: { addEventListener: addSpy, removeEventListener: jest.fn() },
		});
		const env = makeHost();
		talkMode.bindHost(env.host);
		await talkMode.startHandsFree();
		await talkMode.toggleWalk();
		expect(handlers).toHaveLength(1);
		inputs = [];
		handlers[0]();
		await flush();
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('refuses to start when the chosen microphone fell back to another device', async () => {
		sttSettings.settings.inputDeviceId = 'mic-2';
		const env = makeHost();
		talkMode.bindHost(env.host);
		await talkMode.startHandsFree();
		expect(await talkMode.toggleWalk()).toBe(false);
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('stopping hands-free turns walk off', async () => {
		await setup();
		talkMode.stop();
		expect(talkMode.state.walkActive).toBe(false);
	});

	it('flips the tray indicator with walk state', async () => {
		await setup();
		expect(mockInvoke).toHaveBeenCalledWith('walk_mode_indicator', {
			active: true,
		});
		await talkMode.toggleWalk();
		expect(mockInvoke).toHaveBeenCalledWith('walk_mode_indicator', {
			active: false,
		});
	});
});
