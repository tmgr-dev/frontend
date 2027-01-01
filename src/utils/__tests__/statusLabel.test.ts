import { setLocale } from '@/i18n';
import { formatStatusName } from '@/utils/statusLabel';

describe('formatStatusName', () => {
	afterEach(async () => {
		await setLocale('en', { persist: false });
	});

	it('returns empty string for nullish or empty input', () => {
		expect(formatStatusName('')).toBe('');
		expect(formatStatusName(null)).toBe('');
		expect(formatStatusName(undefined)).toBe('');
	});

	it('keeps default English status names unchanged in English locale', async () => {
		await setLocale('en', { persist: false });
		expect(formatStatusName('Backlog')).toBe('Backlog');
		expect(formatStatusName('In progress')).toBe('In progress');
		expect(formatStatusName('In Progress')).toBe('In Progress');
		expect(formatStatusName('Done')).toBe('Done');
		expect(formatStatusName('Archived')).toBe('Archived');
	});

	it('translates untouched default English statuses in Russian locale', async () => {
		await setLocale('ru', { persist: false });
		expect(formatStatusName('Backlog')).toBe('В очереди');
		expect(formatStatusName('In progress')).toBe('В работе');
		expect(formatStatusName('In Progress')).toBe('В работе');
		expect(formatStatusName('Done')).toBe('Готово');
		expect(formatStatusName('Archived')).toBe('Архив');
	});

	it('leaves custom user-renamed statuses untouched in non-English locales', async () => {
		await setLocale('ru', { persist: false });
		expect(formatStatusName('Review')).toBe('Review');
		expect(formatStatusName('My Backlog')).toBe('My Backlog');
		expect(formatStatusName('На проверке')).toBe('На проверке');
	});
});
