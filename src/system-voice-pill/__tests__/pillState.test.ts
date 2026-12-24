import { isRussianLocale, levelBarHeights, pillLabel } from '../pillState';

describe('system voice pill state helpers', () => {
	it('detects russian locales case-insensitively', () => {
		expect(isRussianLocale('ru')).toBe(true);
		expect(isRussianLocale('ru-RU')).toBe(true);
		expect(isRussianLocale('en')).toBe(false);
		expect(isRussianLocale('de')).toBe(false);
	});

	it('returns localized labels for every phase', () => {
		expect(pillLabel('listening', 'en')).toBe('Listening…');
		expect(pillLabel('listening', 'ru')).toBe('Слушаю…');
		expect(pillLabel('listening', 'en', 'hello world')).toBe('hello world');
		expect(pillLabel('listening', 'ru', 'Hands-free')).toBe('Hands-free');
		expect(pillLabel('transcribing', 'en')).toBe('Transcribing…');
		expect(pillLabel('transcribing', 'ru')).toBe('Расшифровываю…');
		expect(pillLabel('done', 'en')).toBe('Inserted');
		expect(pillLabel('done', 'ru')).toBe('Вставлено');
		expect(pillLabel('done', 'en', 'Task created: Buy milk')).toBe(
			'Task created: Buy milk',
		);
		expect(pillLabel('done', 'ru', 'Записано в «Идеи»')).toBe(
			'Записано в «Идеи»',
		);
		expect(pillLabel('error', 'en')).toBe('Cancelled');
		expect(pillLabel('error', 'ru')).toBe('Отменено');
		expect(pillLabel('error', 'en', 'No focused app')).toBe('No focused app');
		expect(pillLabel('hidden', 'en')).toBe('');
	});

	it('clamps audio bar heights within bounds', () => {
		expect(levelBarHeights(0, 0)).toEqual([4, 4, 4, 4, 4]);
		const loud = levelBarHeights(1, 2);
		expect(loud).toHaveLength(5);
		for (const h of loud) {
			expect(h).toBeGreaterThanOrEqual(4);
			expect(h).toBeLessThanOrEqual(20);
		}
		expect(levelBarHeights(Number.NaN, 1)).toEqual([4, 4, 4, 4, 4]);
	});
});
