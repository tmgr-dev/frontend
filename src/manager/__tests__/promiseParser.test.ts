import { parsePromiseUtterance } from '../stt/promiseParser';

const now = new Date(2026, 11, 3, 14, 20, 0);
const TODAY = '2026-12-03';
const TOMORROW = '2026-12-04';

describe('parsePromiseUtterance', () => {
	it('builds routine with due time and ISO string from local components', () => {
		expect(
			parsePromiseUtterance('обещал Пете через час скинуть логи', now),
		).toEqual({
			title: 'Скинуть логи Пете',
			date: TODAY,
			time: '15:20',
			dueAtIso: '2026-12-03T15:20:00',
		});
	});

	it.each([
		['обещал Пете через час скинуть логи', '15:20', 'Скинуть логи Пете'],
		[
			'пообещала Маше через 2 часа прислать макет',
			'16:20',
			'Прислать макет Маше',
		],
		['я обещал Пете через 15 минут позвонить', '14:35', 'Позвонить Пете'],
		['обещала через полчаса скинуть отчет', '14:50', 'Скинуть отчет'],
		['обещал через полтора часа проверить сборку', '15:50', 'Проверить сборку'],
		['обещал через пять минут ответить', '14:25', 'Ответить'],
		[
			'обещал через двадцать пять минут написать Ивану',
			'14:45',
			'Написать Ивану',
		],
		['обещал через 90 минут проверить почту', '15:50', 'Проверить почту'],
		['обещал через минуту ответить', '14:21', 'Ответить'],
		['обещал через два часа прислать файл', '16:20', 'Прислать файл'],
	])('relative offset: %s', (text, time, title) => {
		expect(parsePromiseUtterance(text, now)).toMatchObject({
			title,
			date: TODAY,
			time,
		});
	});

	it.each([
		[
			'I promised Bob in an hour to send the logs',
			'15:20',
			'Send the logs - Bob',
		],
		[
			'I promised in half an hour to send the report',
			'14:50',
			'Send the report',
		],
		['I promised to send the logs in 2 hours', '16:20', 'Send the logs'],
		['I promised Bob in 15 minutes to call him', '14:35', 'Call him - Bob'],
		['I promised to send the logs in 1 hour.', '15:20', 'Send the logs'],
		['I promised to send the logs in one minute', '14:21', 'Send the logs'],
	])('relative offset EN: %s', (text, time, title) => {
		expect(parsePromiseUtterance(text, now)).toMatchObject({
			title,
			date: TODAY,
			time,
		});
	});

	it.each([
		[
			'обещал Пете сегодня в 18:00 скинуть логи',
			TODAY,
			'18:00',
			'Скинуть логи Пете',
		],
		['обещал Пете в 18 скинуть логи', TODAY, '18:00', 'Скинуть логи Пете'],
		['обещал в 13:30 позвонить Пете', TOMORROW, '13:30', 'Позвонить Пете'],
		['обещал в 3 часа написать', TOMORROW, '03:00', 'Написать'],
		['обещал завтра в 10 прислать файл', TOMORROW, '10:00', 'Прислать файл'],
		['обещал завтра утром прислать файл', TOMORROW, '09:00', 'Прислать файл'],
		['обещал вечером скинуть логи', TODAY, '19:00', 'Скинуть логи'],
		['обещал сегодня вечером Пете позвонить', TODAY, '19:00', 'Позвонить Пете'],
		[
			'обещал после обеда отправить документы',
			TOMORROW,
			'14:00',
			'Отправить документы',
		],
		[
			'Пообещала Ане сегодня в 17:30 отправить счет',
			TODAY,
			'17:30',
			'Отправить счет Ане',
		],
	])('absolute time RU: %s', (text, date, time, title) => {
		expect(parsePromiseUtterance(text, now)).toMatchObject({
			title,
			date,
			time,
		});
	});

	it.each([
		['I promised at 5pm to review the PR', TODAY, '17:00', 'Review the PR'],
		['I promised at 17:30 to review the PR', TODAY, '17:30', 'Review the PR'],
		[
			'I promised tomorrow morning to send the logs',
			TOMORROW,
			'09:00',
			'Send the logs',
		],
		[
			'I promised to send the logs tomorrow at 10',
			TOMORROW,
			'10:00',
			'Send the logs',
		],
		['I promised to send the logs at 5 pm', TODAY, '17:00', 'Send the logs'],
		[
			'I promised Anna tomorrow at 10 to send the file',
			TOMORROW,
			'10:00',
			'Send the file - Anna',
		],
	])('absolute time EN: %s', (text, date, time, title) => {
		expect(parsePromiseUtterance(text, now)).toMatchObject({
			title,
			date,
			time,
		});
	});

	it('moves a past clock time to tomorrow', () => {
		expect(
			parsePromiseUtterance('обещал в 10:00 позвонить', now),
		).toMatchObject({
			date: TOMORROW,
			time: '10:00',
		});
	});

	it('rolls midnight over for a relative offset', () => {
		const lateNow = new Date(2026, 11, 3, 23, 50, 0);
		expect(
			parsePromiseUtterance('обещал Пете через час скинуть логи', lateNow),
		).toEqual({
			title: 'Скинуть логи Пете',
			date: TOMORROW,
			time: '00:50',
			dueAtIso: '2026-12-04T00:50:00',
		});
	});

	it('rounds a relative offset up to the next whole minute', () => {
		const withSeconds = new Date(2026, 11, 3, 14, 20, 30);
		expect(
			parsePromiseUtterance('обещал через минуту ответить', withSeconds),
		).toMatchObject({ time: '14:22', date: TODAY });
	});

	it('moves evening to tomorrow once it has passed', () => {
		const night = new Date(2026, 11, 3, 20, 0, 0);
		expect(
			parsePromiseUtterance('обещал вечером скинуть логи', night),
		).toMatchObject({ date: TOMORROW, time: '19:00' });
	});

	it('keeps tomorrow explicit even when the clock is earlier than now', () => {
		expect(
			parsePromiseUtterance('обещал завтра в 9 написать', now),
		).toMatchObject({ date: TOMORROW, time: '09:00' });
	});

	it('tolerates case and punctuation', () => {
		expect(
			parsePromiseUtterance('Обещал, Пете, через час, скинуть логи!', now),
		).toMatchObject({ title: 'Скинуть логи Пете', time: '15:20' });
		expect(
			parsePromiseUtterance('ОБЕЩАЛ Пете ЧЕРЕЗ ЧАС скинуть логи', now),
		).toMatchObject({ title: 'Скинуть логи Пете', time: '15:20' });
		expect(
			parsePromiseUtterance('I PROMISED Bob In An Hour To send the logs.', now),
		).toMatchObject({ title: 'Send the logs - Bob', time: '15:20' });
	});

	it('keeps the order of the what-part when no dative person leads it', () => {
		expect(
			parsePromiseUtterance('обещал через час написать Ивану', now),
		).toMatchObject({ title: 'Написать Ивану' });
	});

	it('drops a leading conjunction from the title', () => {
		expect(
			parsePromiseUtterance('обещал Пете, что скинуть логи через час', now),
		).toMatchObject({ title: 'Скинуть логи Пете' });
	});

	it.each([
		['скинуть логи через час'],
		['I told Bob I would send the logs in an hour'],
		['я просил Петю через час скинуть логи'],
	])('returns null without an opener: %s', (text) => {
		expect(parsePromiseUtterance(text, now)).toBeNull();
	});

	it.each([
		['обещал Пете скинуть логи'],
		['I promised Bob to send the logs'],
		['обещал Пете в 25:00 позвонить'],
	])('returns null without a valid when phrase: %s', (text) => {
		expect(parsePromiseUtterance(text, now)).toBeNull();
	});

	it.each([
		['обещал через час'],
		['обещал Пете через час'],
		['обещал'],
		['I promised in an hour'],
		['I promised Bob in an hour'],
	])('returns null without a what-part: %s', (text) => {
		expect(parsePromiseUtterance(text, now)).toBeNull();
	});

	it.each([[''], ['   '], ['обещал']])(
		'returns null for empty input: %j',
		(text) => {
			expect(parsePromiseUtterance(text, now)).toBeNull();
		},
	);
});

describe('bare numbers are not clock times', () => {
	it.each([
		'I promised to look at two PRs',
		'I promised to look at 2 PRs',
		'я обещал сделать в два раза быстрее',
		'я обещал сделать в 2 раза быстрее',
	])('%j', (text) => {
		expect(
			parsePromiseUtterance(text, new Date(2026, 11, 3, 14, 20, 0)),
		).toBeNull();
	});
});
