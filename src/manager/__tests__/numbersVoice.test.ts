import { routeVoiceInput } from '../stt/commandRouter';
import { sttSettings, talkMode, type TalkActionHost } from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const route = (text: string, numbersActive = false) =>
	routeVoiceInput(text, { rooms: [], numbersActive });

describe('numbers voice router', () => {
	it.each([
		['номера', 'numbers-show'],
		['Покажи номера.', 'numbers-show'],
		['show numbers', 'numbers-show'],
		['убери номера', 'numbers-hide'],
		['hide numbers', 'numbers-hide'],
	])('routes %j to %s regardless of mode', (text, kind) => {
		expect(route(text).kind).toBe(kind);
	});

	it.each([
		['открой 3', { kind: 'number-open', n: 3 }],
		['открой три', { kind: 'number-open', n: 3 }],
		['нажми номер 12', { kind: 'number-open', n: 12 }],
		['реплай 2', { kind: 'number-reply', n: 2 }],
		['ответь на два', { kind: 'number-reply', n: 2 }],
		['скопируй 4', { kind: 'number-copy', n: 4 }],
		['copy 5', { kind: 'number-copy', n: 5 }],
		['reply two', { kind: 'number-reply', n: 2 }],
		['open number 7', { kind: 'number-open', n: 7 }],
	])('routes %j while numbers are active', (text, expected) => {
		expect(route(text, true)).toEqual(expected);
	});

	it('does not route number commands when numbers are off', () => {
		expect(route('открой 3').kind).not.toBe('number-open');
		expect(route('скопируй 4').kind).not.toBe('number-copy');
	});

	it('keeps ordinary phrases out of number commands', () => {
		expect(route('открой чат альфа', true).kind).not.toBe('number-open');
		expect(route('copy the file', true).kind).not.toBe('number-copy');
		expect(route('открой 0', true).kind).not.toBe('number-open');
	});
});

describe('numbers mode controller wiring', () => {
	const calls: string[] = [];
	let count = 2;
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
		copyToClipboard: () => true,
		showNumbers: () => {
			calls.push('show');
			return count;
		},
		hideNumbers: () => calls.push('hide'),
		refreshNumbers: () => calls.push('refresh'),
		numberAction: async (action: string, n: number) => {
			calls.push(`${action}:${n}`);
			return n <= count ? 'ok' : 'missing';
		},
	} as unknown as TalkActionHost;

	beforeEach(() => {
		jest.useFakeTimers();
		calls.length = 0;
		count = 2;
		talkMode.stop();
		sttSettings.settings.techNormalize = false;
		talkMode.bindHost(host);
		talkMode.state.active = true;
		calls.length = 0;
	});
	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	const say = (text: string) =>
		talkMode.processTranscriptForTest(text, 'room-1');

	it('shows numbers then acts on a number', async () => {
		await say('номера');
		expect(talkMode.state.numbersActive).toBe(true);
		await say('реплай 2');
		expect(calls).toContain('reply:2');
		await say('скопируй 1');
		expect(talkMode.state.notice).toBe('copied');
	});

	it('reports a missing number and an empty screen', async () => {
		await say('номера');
		await say('открой 9');
		expect(talkMode.state.error).toBe('number-not-found:9');
		count = 0;
		await say('убери номера');
		expect(talkMode.state.numbersActive).toBe(false);
		await say('номера');
		expect(talkMode.state.numbersActive).toBe(false);
		expect(talkMode.state.error).toBe('nothing-numbered');
	});

	it('hides numbers on stop and on room change', async () => {
		await say('номера');
		talkMode.onRoomChanged();
		expect(talkMode.state.numbersActive).toBe(false);
		expect(calls).toContain('hide');
	});

	it('refreshes badges after a scroll command', async () => {
		await say('номера');
		calls.length = 0;
		await say('прокрути вниз');
		jest.advanceTimersByTime(600);
		expect(calls).toContain('refresh');
	});
});
