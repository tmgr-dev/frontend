import { invoke } from '@tauri-apps/api/core';
import { sttSettings, talkMode, type TalkActionHost } from '../stt/talkMode';
import { talkV4 } from '../stt/talkV4Settings';
import { resetLlmWarmupForTest } from '../stt/voiceLlm';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const mockedInvoke = invoke as jest.Mock;

const makeHost = () => {
	let draft = '';
	const calls: string[] = [];
	const host = {
		getRooms: () => [{ key: 'room-1', title: 'Alpha', slug: 'alpha' }],
		getActiveRoomKey: () => 'room-1',
		getDraftText: () => draft,
		setDraftText: (t: string) => {
			draft = t;
		},
		sendDraft: () => {
			calls.push(`send:${draft}`);
			draft = '';
		},
		selectRoom: (k: string) => calls.push(`select:${k}`),
		scrollBy: () => undefined,
		scrollTo: () => undefined,
		scrollMessage: () => undefined,
		startAutoScroll: () => undefined,
		adjustAutoScroll: () => undefined,
		stopAutoScroll: () => undefined,
		expandLast: () => undefined,
		closeModal: () => undefined,
		nextChat: () => undefined,
		jumpChat: () => undefined,
		nextUnread: () => undefined,
		nextQuestions: () => undefined,
		readAloud: () => undefined,
		showQuestions: () => undefined,
		dropAllQuestions: () => undefined,
		openArtifacts: () => undefined,
		stopAgent: () => undefined,
	} as unknown as TalkActionHost;
	return { host, calls, getDraft: () => draft };
};

const llmCalls = (): number =>
	mockedInvoke.mock.calls.filter((c) => c[0] === 'manager_stt_llm_chat').length;

const setLlm = (patch: Partial<typeof sttSettings.settings.llm>): void => {
	sttSettings.settings.llm = {
		enabled: true,
		baseUrl: 'http://127.0.0.1:11434/v1',
		model: 'm',
		allowRemote: false,
		resolveCommands: false,
		polishDictation: true,

		suggestCommands: false,

		suggestCommandsOrigin: '',
		...patch,
	};
};

describe('auto-polish of dictated segments', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		talkMode.stop();
		mockedInvoke.mockReset();
		resetLlmWarmupForTest();
		sttSettings.settings.sendMode = 'explicit';
		talkV4.update({ selfCorrection: false, confirmDelayMs: 0 });
	});

	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
		sttSettings.settings.llm.enabled = false;
		talkV4.update({ selfCorrection: true, confirmDelayMs: 0 });
	});

	const start = () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		return env;
	};

	it('polishes plain dictation when the toggle is on and reports the call', async () => {
		setLlm({});
		mockedInvoke.mockResolvedValue('Run git status, please.');
		const env = start();
		await talkMode.processTranscriptForTest(
			'um run git status please',
			'room-1',
		);
		expect(env.getDraft()).toBe('Run git status, please.');
		expect(talkMode.state.llmStatus?.kind).toBe('polish');
		expect(talkMode.state.llmStatus?.outcome).toBe('ok');
		expect(talkMode.state.llmStatus?.ms).toBeGreaterThanOrEqual(0);
	});

	it('keeps dictation raw when the polish toggle is off', async () => {
		setLlm({ polishDictation: false });
		const env = start();
		await talkMode.processTranscriptForTest(
			'um run git status please',
			'room-1',
		);
		expect(env.getDraft()).toBe('um run git status please');
		expect(llmCalls()).toBe(0);
		expect(talkMode.state.llmStatus).toBeNull();
	});

	it('does not polish command phrases', async () => {
		setLlm({});
		const env = start();
		await talkMode.processTranscriptForTest('scroll down', 'room-1');
		expect(llmCalls()).toBe(0);
		expect(env.getDraft()).toBe('');
	});

	it('falls back to the original text on timeout and shows the status', async () => {
		setLlm({});
		mockedInvoke.mockRejectedValue(new Error('request timed out'));
		const env = start();
		await talkMode.processTranscriptForTest('raw words here', 'room-1');
		expect(env.getDraft()).toBe('raw words here');
		expect(talkMode.state.llmStatus?.outcome).toBe('timeout');
	});

	it('falls back to the original text on error', async () => {
		setLlm({});
		mockedInvoke.mockRejectedValue(new Error('500 Internal Server Error'));
		const env = start();
		await talkMode.processTranscriptForTest('raw words here', 'room-1');
		expect(env.getDraft()).toBe('raw words here');
		expect(talkMode.state.llmStatus?.outcome).toBe('error');
	});

	it('keeps overlapping segments in order', async () => {
		setLlm({});
		const resolvers: Array<(v: string) => void> = [];
		mockedInvoke.mockImplementation(
			() => new Promise<string>((resolve) => resolvers.push(resolve)),
		);
		const env = start();
		const first = talkMode.processTranscriptForTest('first one', 'room-1');
		const second = talkMode.processTranscriptForTest('second one', 'room-1');
		await Promise.resolve();
		await Promise.resolve();
		expect(resolvers).toHaveLength(1);
		resolvers[0]('First one.');
		await first;
		await Promise.resolve();
		await Promise.resolve();
		expect(resolvers).toHaveLength(2);
		resolvers[1]('Second one.');
		await second;
		expect(env.getDraft()).toBe('First one. Second one.');
	});

	it('undo restores the raw text first, then removes the segment', async () => {
		setLlm({});
		mockedInvoke.mockResolvedValue('Run git status, please.');
		const env = start();
		await talkMode.processTranscriptForTest(
			'um run git status please',
			'room-1',
		);
		expect(env.getDraft()).toBe('Run git status, please.');
		await talkMode.processTranscriptForTest('удали последнее', 'room-1');
		expect(env.getDraft()).toBe('um run git status please');
		await talkMode.processTranscriptForTest('удали последнее', 'room-1');
		expect(env.getDraft()).toBe('');
	});

	it('still polishes the whole draft on the manual command', async () => {
		setLlm({ polishDictation: true });
		mockedInvoke.mockResolvedValue('Polished.');
		const env = start();
		env.host.setDraftText('some draft');
		await talkMode.processTranscriptForTest('polish', 'room-1');
		expect(env.getDraft()).toBe('Polished.');
	});
});

describe('confirmation delay Off', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		talkMode.stop();
		sttSettings.settings.llm.enabled = false;
		talkV4.update({ selfCorrection: false, confirmDelayMs: -1 });
	});

	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
		talkV4.update({ selfCorrection: true, confirmDelayMs: 0 });
	});

	it('runs voice actions immediately with no pending state and keeps undo', async () => {
		sttSettings.settings.sendMode = 'explicit';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		await talkMode.processTranscriptForTest('first part', 'room-1');
		await talkMode.processTranscriptForTest('очисти', 'room-1');
		expect(env.getDraft()).toBe('');
		expect(talkMode.state.pendingActionKind).toBeNull();
		await talkMode.processTranscriptForTest('удали последнее', 'room-1');
		expect(env.getDraft()).toBe('first part');
		await talkMode.processTranscriptForTest('да отправляй', 'room-1');
		expect(env.calls).toEqual(['send:first part']);
		expect(talkMode.state.pendingActionKind).toBeNull();
	});

	it('auto-sends right away without a countdown', async () => {
		sttSettings.settings.sendMode = 'auto';
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		await talkMode.processTranscriptForTest('ship it now', 'room-1');
		expect(env.calls).toEqual(['send:ship it now']);
		expect(talkMode.state.autoSendProgress).toBe(0);
		sttSettings.settings.sendMode = 'explicit';
	});
});
