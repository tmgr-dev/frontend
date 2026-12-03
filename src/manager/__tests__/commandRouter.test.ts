import {
	matchRoom,
	matchWakePhrase,
	parseCustomPhrases,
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
			kind: 'scroll-next-message',
		});
		expect(routeVoiceInput('Прокрути вниз.', { rooms: ROOMS })).toEqual({
			kind: 'scroll-next-message',
		});
		expect(routeVoiceInput('scroll up!', { rooms: ROOMS })).toEqual({
			kind: 'scroll-prev-message',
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

	it('routes exact RU/EN sleep commands without false positives inside dictated sentences', () => {
		for (const phrase of [
			'пауза',
			'Подожди.',
			'не слушай',
			'усни',
			'спящий режим',
			'стоп слушай',
			'отдыхай',
			'тихо',
			'pause',
			'standby',
			'sleep',
			'stop listening',
			'go to sleep!',
		]) {
			expect(routeVoiceInput(phrase, { rooms: ROOMS })).toEqual({
				kind: 'sleep',
			});
		}
		expect(routeVoiceInput('отмена', { rooms: ROOMS })).toEqual({
			kind: 'cancel',
		});
		expect(
			routeVoiceInput('сделай паузу в этом тесте пожалуйста', { rooms: ROOMS }),
		).toEqual({
			kind: 'dictate',
			text: 'сделай паузу в этом тесте пожалуйста',
		});
		expect(
			routeVoiceInput('перерыв', {
				rooms: ROOMS,
				customSleepPhrases: ['перерыв'],
			}),
		).toEqual({ kind: 'sleep' });
	});

	it('matches built-in RU/EN wake phrases, Whisper drift, custom triggers, and trailing remainders', () => {
		expect(matchWakePhrase('ТМГР')).toEqual({
			matched: true,
			phrase: 'тмгр',
			remainder: '',
		});
		expect(matchWakePhrase('нгр.')).toEqual({
			matched: true,
			phrase: 'нгр',
			remainder: '',
		});
		expect(matchWakePhrase('давай продолжим работу!')).toEqual({
			matched: true,
			phrase: 'давай продолжим работу',
			remainder: '',
		});
		expect(matchWakePhrase('Давай продолжим, проверь статус')).toEqual({
			matched: true,
			phrase: 'давай продолжим',
			remainder: 'проверь статус',
		});
		expect(matchWakePhrase('Эй, ТМГР! Открой бэкенд')).toEqual({
			matched: true,
			phrase: 'эй тмгр',
			remainder: 'Открой бэкенд',
		});
		expect(matchWakePhrase("Let's continue: check tests")).toEqual({
			matched: true,
			phrase: "let's continue",
			remainder: 'check tests',
		});
		expect(
			matchWakePhrase('давай работать, проверь логи', [
				...parseCustomPhrases('давай работать, эй бро'),
			]),
		).toEqual({
			matched: true,
			phrase: 'давай работать',
			remainder: 'проверь логи',
		});
		expect(matchWakePhrase('просто обычный разговор').matched).toBe(false);
		expect(matchWakePhrase('атмг тест').matched).toBe(false);
	});

	it('matches multi-machine rooms with RU phonetic aliases, stopwords, and natural openings', () => {
		const multiMachineRooms: RoomMatchCandidate[] = [
			{
				key: 'manager:studio',
				title: 'TMGR-AGY-BYPASS',
				slug: 'manager',
				agent: 'agy',
				machine: 'Mac Studio',
				machineId: 'studio',
			},
			{
				key: 'manager:spark',
				title: 'TMGR',
				slug: 'manager',
				machine: 'Spark Box',
				machineId: 'spark',
			},
			{
				key: 'session:studio:s1',
				title: 'Desktop UI',
				slug: 'desktop-ui',
				agent: 'codex',
				machine: 'Mac Studio',
				machineId: 'studio',
			},
			{
				key: 'session:spark:s2',
				title: 'Auth Service',
				slug: 'auth-service',
				agent: 'claude',
				machine: 'Spark Box',
				machineId: 'spark',
			},
		];

		expect(
			routeVoiceInput('открой кодекс', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'session:studio:s1' });
		expect(
			routeVoiceInput('открой клод', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'session:spark:s2' });
		expect(
			routeVoiceInput('открой байпас', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'manager:studio' });
		expect(
			routeVoiceInput('открой чат тмгр на спарке', {
				rooms: multiMachineRooms,
			}),
		).toMatchObject({ kind: 'switch-room', roomKey: 'manager:spark' });
		expect(
			routeVoiceInput('открой пожалуйста десктоп', {
				rooms: multiMachineRooms,
			}),
		).toMatchObject({ kind: 'switch-room', roomKey: 'session:studio:s1' });
		expect(
			routeVoiceInput('открой аги', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'manager:studio' });
		expect(
			routeVoiceInput('зайди в байпас', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'manager:studio' });
		expect(
			routeVoiceInput('открой нгр на спарке', { rooms: multiMachineRooms }),
		).toMatchObject({ kind: 'switch-room', roomKey: 'manager:spark' });
	});

	it('routes v3 message scroll, teleprompter auto-scroll, first/last chat, and conversational aliases', () => {
		expect(routeVoiceInput('предыдущее сообщение', { rooms: ROOMS })).toEqual({
			kind: 'scroll-prev-message',
		});
		expect(routeVoiceInput('вниз на одно сообщение', { rooms: ROOMS })).toEqual(
			{ kind: 'scroll-next-message' },
		);
		expect(routeVoiceInput('крути вниз потихонечку', { rooms: ROOMS })).toEqual(
			{ kind: 'auto-scroll-start' },
		);
		expect(routeVoiceInput('быстрее', { rooms: ROOMS })).toEqual({
			kind: 'auto-scroll-faster',
		});
		expect(routeVoiceInput('медленнее', { rooms: ROOMS })).toEqual({
			kind: 'auto-scroll-slower',
		});
		expect(routeVoiceInput('стоп скролл', { rooms: ROOMS })).toEqual({
			kind: 'auto-scroll-stop',
		});
		expect(routeVoiceInput('первый чат', { rooms: ROOMS })).toEqual({
			kind: 'first-chat',
		});
		expect(
			routeVoiceInput('давай самый последний чат', { rooms: ROOMS }),
		).toEqual({
			kind: 'last-chat',
		});
		expect(routeVoiceInput('давай следующий чат', { rooms: ROOMS })).toEqual({
			kind: 'next-chat',
		});
		expect(routeVoiceInput('чат выше', { rooms: ROOMS })).toEqual({
			kind: 'prev-chat',
		});
	});

	it('extracts trailing send triggers into dictate-and-send and handles pendingAction stop', () => {
		expect(
			routeVoiceInput('Проверь логи, пожалуйста, отправь.', {
				rooms: ROOMS,
			}),
		).toEqual({
			kind: 'dictate-and-send',
			text: 'Проверь логи, пожалуйста',
		});
		expect(
			routeVoiceInput('Run the tests now. Send!', {
				rooms: ROOMS,
			}),
		).toEqual({
			kind: 'dictate-and-send',
			text: 'Run the tests now',
		});
		expect(
			routeVoiceInput('Сделай билд, приём!', {
				rooms: ROOMS,
				customSendPhrases: ['приём'],
			}),
		).toEqual({
			kind: 'dictate-and-send',
			text: 'Сделай билд',
		});
		expect(
			routeVoiceInput('стоп', { rooms: ROOMS, pendingAction: true }),
		).toEqual({ kind: 'cancel' });
		expect(
			routeVoiceInput('стоп', { rooms: ROOMS, pendingAction: false }),
		).toEqual({ kind: 'dictate', text: 'стоп' });
	});

	describe('voice scroll', () => {
		const route = (t: string, extra = {}) =>
			routeVoiceInput(t, { rooms: ROOMS, ...extra }).kind;

		it.each([
			'вверх',
			'прокрути вверх',
			'сообщение вверх',
			'на одно сообщение вверх',
			'вверх на сообщение',
			'вверх на одно сообщение',
			'скролл вверх на сообщение',
			'листай на сообщение вверх',
			'scroll up',
			'up one message',
			'scroll up by one message',
			'скролль вверх',
			'прокрути вверх, на одно сообщение',
			'на 1 сообщение вверх',
		])('%s -> previous message', (t) => {
			expect(route(t)).toBe('scroll-prev-message');
		});

		it.each([
			'вниз',
			'листай вниз',
			'сообщение вниз',
			'на одно сообщение вниз',
			'вниз на сообщение',
			'скролль вниз на одно сообщение',
			'прокрути вниз на сообщение',
			'scroll down',
			'down one message',
			'scroll down by message',
			'крути вниз',
			'промотай вниз на сообщение пожалуйста',
		])('%s -> next message', (t) => {
			expect(route(t)).toBe('scroll-next-message');
		});

		it.each([
			['страницу вверх', 'scroll-up'],
			['на страницу вверх', 'scroll-up'],
			['прокрути страницу вниз', 'scroll-down'],
			['вниз на страницу', 'scroll-down'],
			['page up', 'scroll-up'],
			['page down', 'scroll-down'],
		])('%s -> page scroll', (t, kind) => {
			expect(route(t)).toBe(kind);
		});

		it.each([
			'прокручивай медленно',
			'медленно листай',
			'скролль медленно',
			'листай медленно',
			'читаю',
		])('%s -> auto-scroll start', (t) => {
			expect(route(t)).toBe('auto-scroll-start');
		});

		it('stop alone stops auto-scroll only while it is active', () => {
			expect(route('стоп', { autoScrollActive: true })).toBe(
				'auto-scroll-stop',
			);
			expect(route('stop', { autoScrollActive: true })).toBe(
				'auto-scroll-stop',
			);
			expect(route('стоп')).not.toBe('auto-scroll-stop');
			expect(
				route('стоп', { autoScrollActive: true, pendingAction: true }),
			).toBe('cancel');
		});

		it('does not hijack other message commands', () => {
			expect(route('скопируй предыдущее сообщение')).not.toMatch(/^scroll/);
			expect(route('ответь на сообщение вверх')).not.toMatch(/^scroll/);
		});
	});
});
