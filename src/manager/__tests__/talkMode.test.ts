import { invoke } from '@tauri-apps/api/core';
import {
	computeRms,
	float32ToPcm16Base64,
	resampleToTarget,
} from '../stt/audioCapture';
import {
	AUTO_SEND_MS,
	defaultSttSettings,
	sttModels,
	sttSettings,
	talkMode,
	type TalkActionHost,
} from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const makeHost = () => {
	let activeRoom = 'room-1';
	let draft = '';
	const calls: string[] = [];
	const host: TalkActionHost = {
		getRooms: () => [
			{ key: 'room-1', title: 'Alpha', slug: 'alpha' },
			{ key: 'room-2', title: 'Backend Auth', slug: 'backend-auth' },
		],
		getActiveRoomKey: () => activeRoom,
		getDraftText: () => draft,
		setDraftText: (t) => {
			draft = t;
		},
		sendDraft: () => {
			calls.push(`send:${activeRoom}:${draft}`);
			draft = '';
		},
		selectRoom: (k) => {
			activeRoom = k;
			calls.push(`select:${k}`);
		},
		scrollBy: (d) => calls.push(`scroll:${d}`),
		scrollTo: (e) => calls.push(`scroll:${e}`),
		expandLast: () => calls.push('expand-last'),
		closeModal: () => calls.push('close-modal'),
		nextChat: (s) => calls.push(`next-chat:${s}`),
		nextUnread: () => calls.push('next-unread'),
		nextQuestions: () => calls.push('next-questions'),
		readAloud: () => calls.push('read-aloud'),
		showQuestions: () => calls.push('show-questions'),
		dropAllQuestions: () => calls.push('drop-all-questions'),
		openArtifacts: () => calls.push('open-artifacts'),
		stopAgent: (k) => calls.push(`stop-agent:${k}`),
	};
	return {
		host,
		calls,
		getDraft: () => draft,
		setActiveRoom: (k: string) => {
			activeRoom = k;
		},
	};
};

describe('talkMode state machine & audio helpers', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		talkMode.stop();
		sttSettings.settings.sendMode = 'auto';
		sttSettings.settings.techNormalize = true;
		sttSettings.settings.wakePhrases = '';
		sttSettings.settings.sleepPhrases = '';
	});

	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	it('defaults to explicit confirmation mode and supports replace, rewrite, cancel, and unmatched navigation guard', async () => {
		expect(defaultSttSettings().sendMode).toBe('explicit');
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('открой чат нетутакого', 'room-1');
		expect(env.getDraft()).toBe('');
		expect(talkMode.state.error).toBe('room-not-found:нетутакого');

		await talkMode.processTranscriptForTest('deploy to staging', 'room-1');
		jest.advanceTimersByTime(AUTO_SEND_MS + 500);
		expect(env.calls).toEqual([]);
		expect(env.getDraft()).toBe('deploy to staging');

		await talkMode.processTranscriptForTest(
			'replace staging with prod',
			'room-1',
		);
		expect(env.getDraft()).toBe('deploy to prod');

		await talkMode.processTranscriptForTest('удали последнее', 'room-1');
		expect(env.getDraft()).toBe('deploy to staging');

		await talkMode.processTranscriptForTest('перепиши', 'room-1');
		expect(env.getDraft()).toBe('');

		await talkMode.processTranscriptForTest('run checks', 'room-1');
		await talkMode.processTranscriptForTest('да отправляй', 'room-1');
		expect(env.calls).toEqual(['send:room-1:run checks']);
	});

	it('auto-sends after countdown in opt-in auto mode and cancels on voice cancel or typing', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('проверь гит статус', 'room-1');
		expect(env.getDraft()).toBe('проверь git статус');
		expect(talkMode.state.autoSendProgress).toBeGreaterThan(0);

		await talkMode.processTranscriptForTest('отмена', 'room-1');
		expect(talkMode.state.autoSendProgress).toBe(0);
		jest.advanceTimersByTime(AUTO_SEND_MS + 500);
		expect(env.calls).toEqual([]);

		await talkMode.processTranscriptForTest('запусти тесты', 'room-1');
		jest.advanceTimersByTime(AUTO_SEND_MS + 200);
		expect(env.calls).toEqual(['send:room-1:проверь git статус запусти тесты']);
	});

	it('does not auto-send in explicit mode until send command is spoken', async () => {
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('hello world', 'room-1');
		jest.advanceTimersByTime(AUTO_SEND_MS + 500);
		expect(env.calls).toEqual([]);

		await talkMode.processTranscriptForTest('отправь', 'room-1');
		expect(env.calls).toEqual(['send:room-1:hello world']);
	});

	it('supports undo-last and clear-draft cleanly', async () => {
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('first part', 'room-1');
		await talkMode.processTranscriptForTest('second part', 'room-1');
		expect(env.getDraft()).toBe('first part second part');

		await talkMode.processTranscriptForTest('удали последнее', 'room-1');
		expect(env.getDraft()).toBe('first part');

		await talkMode.processTranscriptForTest('очисти', 'room-1');
		expect(env.getDraft()).toBe('');
	});

	it('requires two-step confirmation for stop-agent bound to the exact room', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('останови агента', 'room-1');
		expect(talkMode.state.pendingConfirmRoomKey).toBe('room-1');
		expect(env.calls).toEqual([]);

		await talkMode.processTranscriptForTest('да', 'room-1');
		expect(talkMode.state.pendingConfirmRoomKey).toBeNull();
		expect(env.calls).toEqual(['stop-agent:room-1']);
	});

	it('drops stale dictation, send, and stop-agent commands when the active room changed mid-transcription', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		env.host.setDraftText('important draft in room 2');
		env.setActiveRoom('room-2');
		await talkMode.processTranscriptForTest('stale text', 'room-1');
		await talkMode.processTranscriptForTest('отправь', 'room-1');
		await talkMode.processTranscriptForTest('останови агента', 'room-1');
		expect(env.getDraft()).toBe('important draft in room 2');
		expect(env.calls).toEqual([]);
		expect(talkMode.state.pendingConfirmRoomKey).toBeNull();
	});

	it('dismisses unconfigured STT error HUD cleanly on second toggleHandsFree() or stop()', async () => {
		sttSettings.loaded = true;
		sttSettings.settings.engine = 'local';
		sttSettings.settings.localModel = defaultSttSettings().localModel;
		sttModels.loaded = true;
		sttModels.items = [];

		// First Talk click: unconfigured STT surfaces model-not-installed error HUD
		const started = await talkMode.toggleHandsFree();
		expect(started).toBe(false);
		expect(talkMode.state.active).toBe(false);
		expect(talkMode.state.error).toBe('model-not-installed');

		// Second Talk click: closes the HUD and clears the error
		const toggledOff = await talkMode.toggleHandsFree();
		expect(toggledOff).toBe(false);
		expect(talkMode.state.active).toBe(false);
		expect(talkMode.state.pttActive).toBe(false);
		expect(talkMode.state.error).toBeNull();
		expect(talkMode.state.badge).toBe('idle');

		// Re-open into error state, then dismiss via stop() (HUD close button)
		await talkMode.toggleHandsFree();
		expect(talkMode.state.error).toBe('model-not-installed');
		talkMode.stop();
		expect(talkMode.state.active).toBe(false);
		expect(talkMode.state.pttActive).toBe(false);
		expect(talkMode.state.error).toBeNull();
		expect(talkMode.state.badge).toBe('idle');
	});

	it('resamples audio to 16 kHz and encodes PCM16 base64 cleanly', () => {
		const input = new Float32Array(480);
		input.fill(0.5);
		const resampled = resampleToTarget(input, 48_000, 16_000);
		expect(resampled.length).toBe(160);
		expect(computeRms(resampled)).toBeCloseTo(0.5, 2);
		const b64 = float32ToPcm16Base64(new Float32Array([0, 0.5, -0.5]));
		expect(typeof b64).toBe('string');
		expect(b64.length).toBeGreaterThan(0);
	});

	it('enters standby on sleep voice command, preserves draft, ignores speech/commands while sleeping, and wakes cleanly on RU/EN triggers', async () => {
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('keep this draft', 'room-1');
		expect(env.getDraft()).toBe('keep this draft');

		await talkMode.processTranscriptForTest('пауза', 'room-1');
		expect(talkMode.state.standby).toBe(true);
		expect(talkMode.state.badge).toBe('standby');
		expect(env.getDraft()).toBe('keep this draft');

		// While sleeping, ignore normal speech and voice commands completely
		await talkMode.processTranscriptForTest('random background talk', 'room-1');
		await talkMode.processTranscriptForTest('отправь', 'room-1');
		await talkMode.processTranscriptForTest('confirm', 'room-1');
		await talkMode.processTranscriptForTest('очисти', 'room-1');
		await talkMode.processTranscriptForTest('останови агента', 'room-1');
		expect(talkMode.state.standby).toBe(true);
		expect(env.getDraft()).toBe('keep this draft');
		expect(env.calls).toEqual([]);
		expect(talkMode.state.pendingConfirmRoomKey).toBeNull();

		// Whisper RU drift wake phrase ("нгр") wakes cleanly without mutating draft
		await talkMode.processTranscriptForTest('нгр.', 'room-1');
		expect(talkMode.state.standby).toBe(false);
		expect(talkMode.state.badge).toBe('listening');
		expect(env.getDraft()).toBe('keep this draft');
		expect(talkMode.state.lastTranscript).toBe('');

		// Sleep in EN and wake with "давай продолжим работу"
		await talkMode.processTranscriptForTest('go to sleep', 'room-1');
		expect(talkMode.state.standby).toBe(true);
		await talkMode.processTranscriptForTest(
			'давай продолжим работу!',
			'room-1',
		);
		expect(talkMode.state.standby).toBe(false);
		expect(env.getDraft()).toBe('keep this draft');
	});

	it('wakes and processes trailing text or command in a single utterance', async () => {
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		talkMode.enterStandby();
		expect(talkMode.state.standby).toBe(true);

		await talkMode.processTranscriptForTest(
			'давай продолжим, проверь билд',
			'room-1',
		);
		expect(talkMode.state.standby).toBe(false);
		expect(env.getDraft()).toBe('проверь билд');

		talkMode.enterStandby();
		await talkMode.processTranscriptForTest('ТМГР, отправь', 'room-1');
		expect(talkMode.state.standby).toBe(false);
		expect(env.calls).toEqual(['send:room-1:проверь билд']);
	});

	it('supports custom wake and sleep phrases and persists them via sttSettings', async () => {
		const mockedInvoke = invoke as jest.Mock;
		const nextSettings = {
			...defaultSttSettings(),
			wakePhrases: 'давай работать, эй бро',
			sleepPhrases: 'перерыв',
		};
		mockedInvoke.mockResolvedValueOnce({ ...nextSettings, hasApiKey: false });
		const saved = await sttSettings.save(nextSettings);
		expect(saved).toBe(true);
		expect(mockedInvoke).toHaveBeenCalledWith('manager_stt_settings_set', {
			input: expect.objectContaining({
				wakePhrases: 'давай работать, эй бро',
				sleepPhrases: 'перерыв',
			}),
		});
		expect(sttSettings.settings.wakePhrases).toBe('давай работать, эй бро');
		expect(sttSettings.settings.sleepPhrases).toBe('перерыв');

		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('перерыв', 'room-1');
		expect(talkMode.state.standby).toBe(true);

		await talkMode.processTranscriptForTest('эй бро, запусти тесты', 'room-1');
		expect(talkMode.state.standby).toBe(false);
		expect(env.getDraft()).toBe('запусти тесты');
	});

	it('clears mute when entering standby and blocks toggleMute while sleeping', () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		talkMode.toggleMute();
		expect(talkMode.state.muted).toBe(true);
		expect(talkMode.state.badge).toBe('muted');

		talkMode.enterStandby();
		expect(talkMode.state.standby).toBe(true);
		expect(talkMode.state.muted).toBe(false);
		expect(talkMode.state.badge).toBe('standby');

		talkMode.toggleMute();
		expect(talkMode.state.muted).toBe(false);
		expect(talkMode.state.badge).toBe('standby');
	});
});
