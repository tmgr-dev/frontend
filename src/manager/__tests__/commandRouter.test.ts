import {
	matchRoom,
	routeVoiceInput,
	type RoomMatchCandidate,
} from '../stt/commandRouter';

const ROOMS: RoomMatchCandidate[] = [
	{
		key: 'manager:studio',
		title: 'TMGR-AGY-BYPASS',
		slug: 'manager',
		machine: 'studio',
	},
	{
		key: 'session:studio:s1',
		title: 'Frontend Talk Mode',
		slug: 'feat-11562-talk-mode',
		agent: 'codex',
		machine: 'studio',
	},
	{
		key: 'session:spark:s2',
		title: 'Backend Auth',
		slug: 'backend-auth',
		agent: 'claude',
		machine: 'spark',
	},
];

describe('commandRouter', () => {
	it('routes bilingual RU and EN scroll and UI commands', () => {
		expect(routeVoiceInput('вниз', { rooms: ROOMS })).toEqual({
			kind: 'scroll-down',
		});
		expect(routeVoiceInput('Прокрути вниз.', { rooms: ROOMS })).toEqual({
			kind: 'scroll-down',
		});
		expect(routeVoiceInput('scroll up!', { rooms: ROOMS })).toEqual({
			kind: 'scroll-up',
		});
		expect(routeVoiceInput('в самый низ', { rooms: ROOMS })).toEqual({
			kind: 'scroll-bottom',
		});
		expect(routeVoiceInput('scroll to top', { rooms: ROOMS })).toEqual({
			kind: 'scroll-top',
		});
		expect(routeVoiceInput('разверни ответ', { rooms: ROOMS })).toEqual({
			kind: 'expand-last',
		});
		expect(routeVoiceInput('close modal', { rooms: ROOMS })).toEqual({
			kind: 'close-modal',
		});
	});

	it('routes room navigation and fuzzy room switching in RU and EN', () => {
		expect(routeVoiceInput('следующий чат', { rooms: ROOMS })).toEqual({
			kind: 'next-chat',
		});
		expect(routeVoiceInput('previous chat', { rooms: ROOMS })).toEqual({
			kind: 'prev-chat',
		});
		expect(routeVoiceInput('где непрочитанные', { rooms: ROOMS })).toEqual({
			kind: 'next-unread',
		});
		expect(routeVoiceInput('где вопросы', { rooms: ROOMS })).toEqual({
			kind: 'next-questions',
		});
		expect(routeVoiceInput('открой бэкенд аус', { rooms: ROOMS })).toEqual({
			kind: 'switch-room',
			roomKey: 'session:spark:s2',
			roomTitle: 'Backend Auth',
		});
		expect(
			routeVoiceInput('switch to frontend talk', { rooms: ROOMS }),
		).toEqual({
			kind: 'switch-room',
			roomKey: 'session:studio:s1',
			roomTitle: 'Frontend Talk Mode',
		});
	});

	it('rejects ambiguous room matches instead of guessing wrong', () => {
		const tied: RoomMatchCandidate[] = [
			{ key: 'a', title: 'Alpha API' },
			{ key: 'b', title: 'Alpha UI' },
		];
		expect(matchRoom('alpha', tied)).toEqual({ ambiguous: true });
		expect(routeVoiceInput('open alpha', { rooms: tied })).toEqual({
			kind: 'room-not-found',
			query: 'alpha',
			ambiguous: true,
		});
	});

	it('routes combo one-shot room+message commands with optional tech normalization', () => {
		expect(
			routeVoiceInput('в чат бэкенд напиши сделай ребейз и пулл реквест', {
				rooms: ROOMS,
				techNormalize: true,
			}),
		).toEqual({
			kind: 'combo-say',
			roomKey: 'session:spark:s2',
			roomTitle: 'Backend Auth',
			text: 'сделай rebase и PR',
		});
		expect(
			routeVoiceInput('in frontend talk say run the tests', {
				rooms: ROOMS,
				techNormalize: true,
			}),
		).toEqual({
			kind: 'combo-say',
			roomKey: 'session:studio:s1',
			roomTitle: 'Frontend Talk Mode',
			text: 'run the tests',
		});
	});

	it('routes draft, send, and session actions', () => {
		expect(routeVoiceInput('отправь', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('отправить', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('да отправить', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('поехали!', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('clear draft', { rooms: ROOMS })).toEqual({
			kind: 'clear-draft',
		});
		expect(routeVoiceInput('удали последнее', { rooms: ROOMS })).toEqual({
			kind: 'undo-last',
		});
		expect(routeVoiceInput('прочитай ответ', { rooms: ROOMS })).toEqual({
			kind: 'read-aloud',
		});
		expect(routeVoiceInput('тише', { rooms: ROOMS })).toEqual({
			kind: 'stop-speaking',
		});
		expect(routeVoiceInput('покажи вопросы', { rooms: ROOMS })).toEqual({
			kind: 'show-questions',
		});
		expect(routeVoiceInput('дропни все вопросы', { rooms: ROOMS })).toEqual({
			kind: 'drop-all-questions',
		});
		expect(routeVoiceInput('открой артефакты', { rooms: ROOMS })).toEqual({
			kind: 'open-artifacts',
		});
		expect(routeVoiceInput('останови агента', { rooms: ROOMS })).toEqual({
			kind: 'stop-agent',
		});
		expect(routeVoiceInput('да отправляй', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('подтверждаю', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('yes send', { rooms: ROOMS })).toEqual({
			kind: 'send',
		});
		expect(routeVoiceInput('перепиши', { rooms: ROOMS })).toEqual({
			kind: 'rewrite',
		});
		expect(routeVoiceInput('start over', { rooms: ROOMS })).toEqual({
			kind: 'rewrite',
		});
		expect(routeVoiceInput('замени привет на пока', { rooms: ROOMS })).toEqual({
			kind: 'replace-draft',
			from: 'привет',
			to: 'пока',
		});
		expect(routeVoiceInput('replace foo with bar', { rooms: ROOMS })).toEqual({
			kind: 'replace-draft',
			from: 'foo',
			to: 'bar',
		});
		expect(
			routeVoiceInput('открой несуществующий чат', { rooms: ROOMS }),
		).toEqual({
			kind: 'room-not-found',
			query: 'несуществующий чат',
			ambiguous: false,
		});
		expect(routeVoiceInput('переключи неизвестный', { rooms: ROOMS })).toEqual({
			kind: 'room-not-found',
			query: 'неизвестный',
			ambiguous: false,
		});
	});

	it('requires a separate confirmation utterance for stop-agent and treats casual sentences as dictation', () => {
		expect(routeVoiceInput('останови агента да', { rooms: ROOMS })).toEqual({
			kind: 'dictate',
			text: 'останови агента да',
		});
		expect(
			routeVoiceInput('да', {
				rooms: ROOMS,
				pendingConfirmation: 'stop-agent',
			}),
		).toEqual({ kind: 'confirm-stop-agent' });
		expect(
			routeVoiceInput('нет', {
				rooms: ROOMS,
				pendingConfirmation: 'stop-agent',
			}),
		).toEqual({ kind: 'cancel-stop-agent' });
		expect(
			routeVoiceInput('please send me the logs tomorrow', { rooms: ROOMS }),
		).toEqual({
			kind: 'dictate',
			text: 'please send me the logs tomorrow',
		});
	});
});
