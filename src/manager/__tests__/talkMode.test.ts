import { invoke } from '@tauri-apps/api/core';
import {
	computeRms,
	float32ToPcm16Base64,
	resampleToTarget,
	SttAudioCapture,
} from '../stt/audioCapture';
import {
	AUTO_SEND_MS,
	defaultSttSettings,
	PENDING_ACTION_MS,
	sttModels,
	sttSettings,
	talkMode,
	type TalkActionHost,
} from '../stt/talkMode';
import { talkV4 } from '../stt/talkV4Settings';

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
		scrollMessage: (d) => calls.push(`scroll-msg:${d}`),
		startAutoScroll: () => calls.push('auto-scroll:start'),
		adjustAutoScroll: (delta) => calls.push(`auto-scroll:adjust:${delta}`),
		stopAutoScroll: () => calls.push('auto-scroll:stop'),
		expandLast: () => calls.push('expand-last'),
		closeModal: () => calls.push('close-modal'),
		nextChat: (s) => calls.push(`next-chat:${s}`),
		jumpChat: (edge) => calls.push(`jump-chat:${edge}`),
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
		sttSettings.settings.allowBackgroundFocus = false;
		sttSettings.settings.focusPhrases = '';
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
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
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

	it('routes expanded send Whisper-drift and clear-draft variants', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		for (const phrase of ['управить', 'попрать', 'i pray', 'appraise']) {
			env.host.setDraftText('hello');
			await talkMode.processTranscriptForTest(phrase, 'room-1');
			expect(env.calls).toContain('send:room-1:hello');
		}

		for (const phrase of [
			'очистить инпут',
			'очистить поле ввода',
			'clear input',
		]) {
			env.host.setDraftText('draft text');
			await talkMode.processTranscriptForTest(phrase, 'room-1');
			jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
			expect(env.getDraft()).toBe('');
		}
	});

	it('supports custom send phrases and persists them via sttSettings', async () => {
		const mockedInvoke = invoke as jest.Mock;
		const nextSettings = {
			...defaultSttSettings(),
			sendPhrases: 'пуляй, fire away',
		};
		mockedInvoke.mockResolvedValueOnce({
			...nextSettings,
			hasApiKey: false,
			hasLlmApiKey: false,
		});
		const saved = await sttSettings.save(nextSettings);
		expect(saved).toBe(true);
		expect(sttSettings.settings.sendPhrases).toBe('пуляй, fire away');

		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		env.host.setDraftText('ship it');

		await talkMode.processTranscriptForTest('пуляй', 'room-1');
		expect(env.calls).toContain('send:room-1:ship it');
	});

	it('does not call Tier-2 LLM when disabled by default', async () => {
		const mockedInvoke = invoke as jest.Mock;
		mockedInvoke.mockClear();
		sttSettings.settings.llm.enabled = false;
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		await talkMode.processTranscriptForTest('просто текст', 'room-1');
		expect(mockedInvoke).not.toHaveBeenCalledWith(
			'manager_stt_llm_chat',
			expect.anything(),
		);
		expect(env.getDraft()).toBe('просто текст');
	});

	it('resolves ambiguous commands and room-not-found via Tier-2 LLM and fails open on errors', async () => {
		const mockedInvoke = invoke as jest.Mock;
		sttSettings.settings.llm = {
			enabled: true,
			baseUrl: 'http://127.0.0.1:11434/v1',
			model: 'qwen2.5:7b',
			allowRemote: false,
			resolveCommands: true,
			polishDictation: false,
			suggestCommands: false,
			suggestCommandsOrigin: '',
		};

		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		mockedInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				return '{"kind":"switch-room","roomKey":"room-2"}';
			}
			return undefined;
		});
		await talkMode.processTranscriptForTest(
			'открой бекенд пожалуйста',
			'room-1',
		);
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.calls).toContain('select:room-2');

		mockedInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				throw new Error('500 Internal Server Error');
			}
			return undefined;
		});
		await talkMode.processTranscriptForTest('обычная короткая фраза', 'room-2');
		expect(env.getDraft()).toBe('обычная короткая фраза');

		mockedInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				return 'not valid json';
			}
			return undefined;
		});
		await talkMode.processTranscriptForTest('ещё фраза', 'room-2');
		expect(env.getDraft()).toBe('обычная короткая фраза ещё фраза');
	});

	it('polishes dictated text via voice command and fails open on error', async () => {
		const mockedInvoke = invoke as jest.Mock;
		sttSettings.settings.llm = {
			enabled: true,
			baseUrl: 'http://127.0.0.1:11434/v1',
			model: 'qwen2.5:7b',
			allowRemote: false,
			resolveCommands: true,
			polishDictation: true,
			suggestCommands: false,
			suggestCommandsOrigin: '',
		};

		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		env.host.setDraftText('ну типа запусти git status пожалуйста');

		mockedInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				return 'Запусти `git status`, пожалуйста.';
			}
			return undefined;
		});
		await talkMode.processTranscriptForTest('отредактируй', 'room-1');
		expect(env.getDraft()).toBe('Запусти `git status`, пожалуйста.');

		mockedInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				throw new Error('timeout');
			}
			return undefined;
		});
		await talkMode.processTranscriptForTest('polish', 'room-1');
		expect(env.getDraft()).toBe('Запусти `git status`, пожалуйста.');
	});

	it('supports targeted delete-last-sentence, delete-last-paragraph, and Russian chat switching', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;

		env.host.setDraftText('First sentence. Second sentence.');
		await talkMode.processTranscriptForTest(
			'удали последнее предложение',
			'room-1',
		);
		expect(env.getDraft()).toBe('First sentence.');

		env.host.setDraftText('First paragraph.\nSecond paragraph.');
		await talkMode.processTranscriptForTest('delete last paragraph', 'room-1');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.getDraft()).toBe('First paragraph.');

		await talkMode.processTranscriptForTest('удали все в инпуте', 'room-1');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.getDraft()).toBe('');

		for (const phrase of [
			'покажи чат backend',
			'перейди к чату backend',
			'открой чат backend',
		]) {
			await talkMode.processTranscriptForTest(phrase, 'room-1');
			jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
			expect(env.calls).toContain('select:room-2');
		}
	});

	it('blocks hands-free dictation & commands when unfocused and restores listening/standby on focus', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.state.standby = false;
		talkMode.setWindowFocused(true);

		talkMode.setWindowFocused(false);
		expect(talkMode.state.badge).toBe('unfocused');
		env.calls.length = 0;

		await talkMode.processTranscriptForTest(
			'не должно попасть в инпут',
			'room-1',
		);
		await talkMode.processTranscriptForTest('отправь', 'room-1');
		expect(env.getDraft()).toBe('');
		expect(env.calls).toEqual([]);

		talkMode.setWindowFocused(true);
		expect(talkMode.state.badge).toBe('listening');

		talkMode.enterStandby();
		expect(talkMode.state.badge).toBe('standby');
		talkMode.setWindowFocused(false);
		expect(talkMode.state.badge).toBe('unfocused');
		env.calls.length = 0;
		talkMode.setWindowFocused(true);
		expect(talkMode.state.badge).toBe('standby');
	});

	it('routes message scroll, teleprompter auto-scroll, and first/last chat immediately at 0s', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(true);

		await talkMode.processTranscriptForTest('предыдущее сообщение', 'room-1');
		await talkMode.processTranscriptForTest('следующее сообщение', 'room-1');
		await talkMode.processTranscriptForTest('крути вниз потихоньку', 'room-1');
		await talkMode.processTranscriptForTest('быстрее', 'room-1');
		await talkMode.processTranscriptForTest('медленнее', 'room-1');
		await talkMode.processTranscriptForTest('стоп скролл', 'room-1');
		await talkMode.processTranscriptForTest('первый чат', 'room-1');
		await talkMode.processTranscriptForTest('последний чат', 'room-1');

		expect(talkMode.state.pendingActionKind).toBeNull();
		expect(env.calls).toEqual([
			'scroll-msg:prev',
			'scroll-msg:next',
			'auto-scroll:start',
			'auto-scroll:adjust:1',
			'auto-scroll:adjust:-1',
			'auto-scroll:stop',
			'jump-chat:first',
			'jump-chat:last',
		]);
	});

	it('triggers 3s pending action countdown for trailing send and consequential commands, supporting cancel and Now', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(true);
		sttSettings.settings.sendMode = 'explicit';

		// Trailing send triggers 3s countdown and executes after 3s silence
		await talkMode.processTranscriptForTest(
			'Привет, проверь тесты, отправь.',
			'room-1',
		);
		expect(env.getDraft()).toBe('Привет, проверь тесты');
		expect(talkMode.state.pendingActionKind).toBe('send');
		expect(env.calls).toEqual([]);

		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(talkMode.state.pendingActionKind).toBeNull();
		expect(env.calls).toEqual(['send:room-1:Привет, проверь тесты']);

		// clear-draft in Hands-Free starts 3s countdown and can be cancelled by voice "стоп"
		env.host.setDraftText('keep me');
		await talkMode.processTranscriptForTest('очисти черновик', 'room-1');
		expect(talkMode.state.pendingActionKind).toBe('clear-draft');
		expect(env.getDraft()).toBe('keep me');
		await talkMode.processTranscriptForTest('стоп', 'room-1');
		expect(talkMode.state.pendingActionKind).toBeNull();
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.getDraft()).toBe('keep me');

		// delete-last-paragraph starts 3s countdown and can be executed immediately via Now
		env.host.setDraftText('First paragraph\nSecond paragraph');
		await talkMode.processTranscriptForTest('удали последний абзац', 'room-1');
		expect(talkMode.state.pendingActionKind).toBe('delete-last-paragraph');
		talkMode.executePendingActionNow();
		expect(talkMode.state.pendingActionKind).toBeNull();
		expect(env.getDraft()).toBe('First paragraph');

		// switch-room and open-artifacts start 3s countdown
		await talkMode.processTranscriptForTest('открой артефакты', 'room-1');
		expect(talkMode.state.pendingActionKind).toBe('open-artifacts');
		talkMode.cancelPendingAction();
		expect(talkMode.state.pendingActionKind).toBeNull();

		await talkMode.processTranscriptForTest('открой чат backend', 'room-1');
		expect(talkMode.state.pendingActionKind).toBe('switch-room');
		expect(talkMode.state.pendingActionTarget).toBe('Backend Auth');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.calls).toContain('select:room-2');
	});

	it('passes ideal deviceId to getUserMedia and falls back to default if unavailable', async () => {
		const originalMediaDevices = navigator.mediaDevices;
		const stopTrack = jest.fn();
		const fakeStream = {
			getTracks: () => [{ stop: stopTrack }],
			getAudioTracks: () => [],
		} as unknown as MediaStream;
		const getUserMedia = jest
			.fn()
			.mockRejectedValueOnce(new Error('OverconstrainedError'))
			.mockResolvedValueOnce(fakeStream);
		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: { getUserMedia },
		});

		const capture = new SttAudioCapture({
			onLevel: () => undefined,
			onSegment: () => undefined,
			onError: () => undefined,
		});
		// AudioContext may not exist in jsdom; stop cleanly after getUserMedia check
		await capture.start(false, 'usb-mic-123').catch(() => undefined);
		expect(getUserMedia).toHaveBeenNthCalledWith(1, {
			audio: expect.objectContaining({
				deviceId: { ideal: 'usb-mic-123' },
			}),
		});
		expect(getUserMedia).toHaveBeenNthCalledWith(2, {
			audio: expect.not.objectContaining({
				deviceId: expect.anything(),
			}),
		});
		capture.stop();

		Object.defineProperty(navigator, 'mediaDevices', {
			configurable: true,
			value: originalMediaDevices,
		});
	});

	it('wakes Manager window from background only when allowBackgroundFocus is enabled and phrase matches, keeping dictation/commands blocked', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(false);
		env.calls.length = 0;
		(invoke as jest.Mock).mockClear();
		(invoke as jest.Mock).mockResolvedValue(undefined);

		// Disabled by default -> focus phrase ignored
		await talkMode.processTranscriptForTest('hey manager', 'room-1');
		expect(invoke).not.toHaveBeenCalledWith('hotkey_open', {
			target: 'manager',
		});

		// Enabled -> matching built-in or custom focus phrase calls hotkey_open
		sttSettings.settings.allowBackgroundFocus = true;
		sttSettings.settings.focusPhrases = 'покажись';
		await talkMode.processTranscriptForTest('обычный текст', 'room-1');
		await talkMode.processTranscriptForTest('отправь', 'room-1');
		expect(env.getDraft()).toBe('');
		expect(env.calls).toEqual([]);
		expect(invoke).not.toHaveBeenCalledWith('hotkey_open', {
			target: 'manager',
		});

		await talkMode.processTranscriptForTest('Эй, менеджер!', 'room-1');
		expect(invoke).toHaveBeenCalledWith('hotkey_open', { target: 'manager' });
		expect(env.getDraft()).toBe('');

		(invoke as jest.Mock).mockClear();
		await talkMode.processTranscriptForTest('покажись', 'room-1');
		expect(invoke).toHaveBeenCalledWith('hotkey_open', { target: 'manager' });

		// Focus race: audio captured while unfocused must not dictate/execute if window gains focus before STT returns
		talkMode.setWindowFocused(true);
		await talkMode.processTranscriptForTest(
			'удали все в инпуте',
			'room-1',
			false,
		);
		await talkMode.processTranscriptForTest(
			'не должно попасть',
			'room-1',
			false,
		);
		expect(env.getDraft()).toBe('');
		expect(talkMode.state.pendingActionKind).toBeNull();

		// Draft-mutation guard: typing or dictating during pending clear-draft/send cancels the pending action
		env.host.setDraftText('original text');
		await talkMode.processTranscriptForTest('очисти черновик', 'room-1');
		expect(talkMode.state.pendingActionKind).toBe('clear-draft');
		env.host.setDraftText('original text plus typed');
		talkMode.onUserTyped();
		expect(talkMode.state.pendingActionKind).toBeNull();
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.getDraft()).toBe('original text plus typed');
	});

	it('drops in-flight LLM-routed transcript if window blurs while LLM is unresolved (even if refocused later)', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(true);
		sttSettings.settings.llm = {
			enabled: true,
			baseUrl: 'http://127.0.0.1:11434/v1',
			model: 'qwen2.5:7b',
			allowRemote: false,
			resolveCommands: true,
			polishDictation: false,
			suggestCommands: false,
			suggestCommandsOrigin: '',
		};

		let resolveLlm!: (val: string) => void;
		(invoke as jest.Mock).mockImplementation((cmd: string) => {
			if (cmd === 'manager_stt_llm_chat') {
				return new Promise<string>((r) => {
					resolveLlm = r;
				});
			}
			return Promise.resolve(undefined);
		});

		const pending = talkMode.processTranscriptForTest(
			'открой что-нибудь неясное',
			'room-1',
		);
		await Promise.resolve();
		talkMode.setWindowFocused(false);
		talkMode.setWindowFocused(true);
		resolveLlm('{"kind":"switch-room","roomKey":"room-2"}');
		await pending;

		expect(env.calls).not.toContain('select:room-2');
		expect(talkMode.state.pendingActionKind).toBeNull();
	});
	it('uses the configured confirmation delay for pending actions and auto-send', async () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		talkMode.setWindowFocused(true);
		sttSettings.settings.sendMode = 'explicit';
		talkV4.update({ confirmDelayMs: 5000 });
		try {
			env.host.setDraftText('keep me');
			await talkMode.processTranscriptForTest('очисти черновик', 'room-1');
			expect(talkMode.state.pendingActionKind).toBe('clear-draft');
			expect(talkMode.state.pendingActionRemainingMs).toBe(5000);
			jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
			expect(talkMode.state.pendingActionKind).toBe('clear-draft');
			jest.advanceTimersByTime(2100);
			expect(talkMode.state.pendingActionKind).toBeNull();
			expect(env.getDraft()).toBe('');

			talkV4.update({ confirmDelayMs: 1500 });
			env.host.setDraftText('again');
			await talkMode.processTranscriptForTest('очисти черновик', 'room-1');
			expect(talkMode.state.pendingActionRemainingMs).toBe(1500);
			jest.advanceTimersByTime(1600);
			expect(talkMode.state.pendingActionKind).toBeNull();
		} finally {
			talkV4.update({ confirmDelayMs: 0 });
		}
	});
});
