import { routeVoiceInput } from '../stt/commandRouter';
import {
	PENDING_ACTION_MS,
	sttSettings,
	talkMode,
	type TalkActionHost,
} from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const NOW = new Date(2026, 11, 3, 14, 20, 0);

describe('promise routine routing', () => {
	it('routes a promise utterance to a routine command', () => {
		expect(
			routeVoiceInput('обещал Пете через час скинуть логи', {
				rooms: [],
				now: NOW,
			}),
		).toEqual({
			kind: 'promise-routine',
			original: 'обещал Пете через час скинуть логи',
			title: 'Скинуть логи Пете',
			date: '2026-12-03',
			time: '15:20',
		});
	});

	it('keeps ordinary dictation and time-less promises as dictation', () => {
		expect(
			routeVoiceInput('я обещал скинуть логи', { rooms: [], now: NOW }).kind,
		).toBe('dictate');
		expect(
			routeVoiceInput('через час скинуть логи', { rooms: [], now: NOW }).kind,
		).toBe('dictate');
	});
});

describe('promise routine execution', () => {
	const created: Array<{ title: string; date: string; time: string }> = [];
	let succeed = true;
	const host = {
		getRooms: () => [],
		getActiveRoomKey: () => 'room-1',
		getDraftText: () => '',
		setDraftText: () => undefined,
		sendDraft: () => undefined,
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
		createRoutine: async (input: {
			title: string;
			date: string;
			time: string;
		}) => {
			created.push(input);
			return succeed;
		},
	} as unknown as TalkActionHost;

	beforeEach(() => {
		jest.useFakeTimers();
		jest.setSystemTime(NOW);
		created.length = 0;
		succeed = true;
		talkMode.stop();
		sttSettings.settings.techNormalize = false;
		talkMode.bindHost(host);
		talkMode.state.active = true;
	});
	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	const say = (text: string) =>
		talkMode.processTranscriptForTest(text, 'room-1');

	it('waits for the undo window, then creates the routine', async () => {
		await say('обещал Пете через час скинуть логи');
		expect(talkMode.state.pendingActionKind).toBe('create-routine');
		expect(created).toHaveLength(0);
		await jest.advanceTimersByTimeAsync(PENDING_ACTION_MS + 200);
		expect(created).toEqual([
			{ title: 'Скинуть логи Пете', date: '2026-12-03', time: '15:20' },
		]);
		expect(talkMode.state.notice).toBe('routineCreated');
	});

	it('does not create anything when cancelled', async () => {
		await say('обещал Пете через час скинуть логи');
		await say('стоп');
		await jest.advanceTimersByTimeAsync(PENDING_ACTION_MS + 200);
		expect(created).toHaveLength(0);
	});

	it('puts the original text into the draft when the routine is cancelled', async () => {
		let draft = '';
		const h = {
			...host,
			getDraftText: () => draft,
			setDraftText: (t: string) => {
				draft = t;
			},
		} as TalkActionHost;
		talkMode.bindHost(h);
		await say('обещал Пете через час скинуть логи');
		await say('стоп');
		expect(draft).toContain('обещал Пете через час скинуть логи');
		expect(created).toHaveLength(0);
	});

	it('reports a failed creation', async () => {
		succeed = false;
		await say('обещал Пете через час скинуть логи');
		await jest.advanceTimersByTimeAsync(PENDING_ACTION_MS + 200);
		expect(talkMode.state.error).toBe('routine-failed');
	});
});
