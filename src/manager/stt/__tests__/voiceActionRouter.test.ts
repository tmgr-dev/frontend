import type { Page, PageSummary } from '@/actions/tmgr/pages';
import type { Status } from '@/actions/tmgr/statuses';
import {
	executeVoiceAction,
	formatTimestampedBullet,
	matchPageByTitle,
	parseVoiceAction,
	type VoiceActionDeps,
} from '../voiceActionRouter';

const fixedNow = new Date(2026, 11, 3, 14, 25, 0);

const makePage = (
	id: number,
	title: string,
	deletedAt: string | null = null,
): PageSummary => ({
	id,
	title,
	slug: `page-${id}`,
	type: 'plain',
	parent_id: null,
	position: id,
	pinned: false,
	updated_at: '2026-12-03T10:00:00Z',
	deleted_at: deletedAt,
});

const makeDeps = (overrides: Partial<VoiceActionDeps> = {}) => ({
	now: jest.fn(() => fixedNow),
	getWorkspaceId: jest.fn(async () => 42),
	getStatuses: jest.fn(async () => [
		{
			id: 7,
			name: 'To Do',
			color: '#ccc',
			type: 'default',
			user_id: 1,
			created_at: '',
			updated_at: '',
			pivot: { workspace_id: 42, status_id: 7, is_active: 1, order: 0 },
		} as Status,
	]),
	createTask: jest.fn(async () => ({ id: 101 })),
	createDailyTask: jest.fn(async () => ({ id: 201 })),
	createScheduledRoutine: jest.fn(async () => ({ id: 202 })),
	getPages: jest.fn(async () => [
		makePage(1, 'Quick Notes'),
		makePage(2, 'Идеи'),
		makePage(3, 'Project Roadmap'),
	]),
	appendToPage: jest.fn(async (id) => ({ id, title: 'Appended' }) as Page),
	createPage: jest.fn(
		async (payload) => ({ id: 99, title: payload.title }) as Page,
	),
	...overrides,
});

describe('parseVoiceAction', () => {
	it.each([
		[
			'Задача: купить молоко',
			{ kind: 'task', title: 'Купить молоко', lang: 'ru' },
		],
		[
			'Создай задачу проверить релиз',
			{ kind: 'task', title: 'Проверить релиз', lang: 'ru' },
		],
		[
			'Task: fix login timeout',
			{ kind: 'task', title: 'Fix login timeout', lang: 'en' },
		],
		[
			'Create a task update docs',
			{ kind: 'task', title: 'Update docs', lang: 'en' },
		],
	])('parses task command %s', (input, expected) => {
		expect(parseVoiceAction(input, 'Quick Notes', fixedNow)).toEqual(expected);
	});

	it.each([
		[
			'Напомни через час позвонить врачу',
			{
				kind: 'routine',
				title: 'Через час позвонить врачу',
				raw: 'через час позвонить врачу',
				lang: 'ru',
			},
		],
		[
			'Рутина: выпить воды',
			{ kind: 'routine', title: 'Выпить воды', raw: 'выпить воды', lang: 'ru' },
		],
		[
			'Remind me tomorrow at 9am to send the report',
			{
				kind: 'routine',
				title: 'Tomorrow at 9am to send the report',
				raw: 'tomorrow at 9am to send the report',
				lang: 'en',
			},
		],
		[
			'Routine: review pull requests',
			{
				kind: 'routine',
				title: 'Review pull requests',
				raw: 'review pull requests',
				lang: 'en',
			},
		],
	])('parses routine/reminder command %s', (input, expected) => {
		expect(parseVoiceAction(input, 'Quick Notes', fixedNow)).toEqual(expected);
	});

	it('routes promise utterances directly to routine', () => {
		expect(
			parseVoiceAction(
				'обещал Пете через час скинуть логи',
				'Quick Notes',
				fixedNow,
			),
		).toEqual({
			kind: 'routine',
			title: 'Скинуть логи Пете',
			raw: 'обещал Пете через час скинуть логи',
			lang: 'ru',
		});
	});

	it.each([
		[
			'Запиши в страницу Идеи: добавить темную тему',
			{
				kind: 'page_append',
				pageQuery: 'Идеи',
				text: 'добавить темную тему',
				lang: 'ru',
			},
		],
		[
			'Добавь в страницу «Мои идеи» новая фича',
			{
				kind: 'page_append',
				pageQuery: 'Мои идеи',
				text: 'новая фича',
				lang: 'ru',
			},
		],
		[
			'Запиши в страницу Идеи проверить метрики',
			{
				kind: 'page_append',
				pageQuery: 'Идеи',
				text: 'проверить метрики',
				lang: 'ru',
			},
		],
		[
			'Add to page Project Roadmap: launch voice inbox',
			{
				kind: 'page_append',
				pageQuery: 'Project Roadmap',
				text: 'launch voice inbox',
				lang: 'en',
			},
		],
		[
			'Append to page Ideas, test fuzzy matching',
			{
				kind: 'page_append',
				pageQuery: 'Ideas',
				text: 'test fuzzy matching',
				lang: 'en',
			},
		],
	])('parses page append command %s', (input, expected) => {
		expect(parseVoiceAction(input, 'Quick Notes', fixedNow)).toEqual(expected);
	});

	it.each([
		[
			'Запомни: код от домофона 1234',
			'Quick Notes',
			{
				kind: 'note',
				pageQuery: 'Quick Notes',
				text: 'код от домофона 1234',
				lang: 'ru',
			},
		],
		[
			'Remember: renew SSL certificate',
			'Inbox',
			{
				kind: 'note',
				pageQuery: 'Inbox',
				text: 'renew SSL certificate',
				lang: 'en',
			},
		],
		[
			'Просто мысль по дороге домой',
			'Quick Notes',
			{
				kind: 'note',
				pageQuery: 'Quick Notes',
				text: 'Просто мысль по дороге домой',
				lang: 'ru',
			},
		],
	])('parses quick note and fallback %s', (input, defaultPage, expected) => {
		expect(parseVoiceAction(input, defaultPage, fixedNow)).toEqual(expected);
	});

	it('returns null for blank input', () => {
		expect(parseVoiceAction('   ')).toBeNull();
	});
});

describe('matchPageByTitle', () => {
	const pages = [
		makePage(1, 'Quick Notes'),
		makePage(2, 'Идеи'),
		makePage(3, 'Идеи для запуска'),
		makePage(4, 'Ёлка и подарки'),
		makePage(5, 'Удалённая страница', '2026-12-01T00:00:00Z'),
	];

	it('prefers exact match over prefix and normalizes case and ё/е', () => {
		expect(matchPageByTitle(pages, 'идеи')?.id).toBe(2);
		expect(matchPageByTitle(pages, 'Елка и подарки')?.id).toBe(4);
	});

	it('matches prefix, substring, and minor typos', () => {
		expect(matchPageByTitle(pages, 'Quick')?.id).toBe(1);
		expect(matchPageByTitle(pages, 'запуска')?.id).toBe(3);
		expect(matchPageByTitle(pages, 'Quik Notes')?.id).toBe(1);
	});

	it('ignores deleted pages and rejects unrelated queries', () => {
		expect(matchPageByTitle(pages, 'Удалённая страница')).toBeNull();
		expect(matchPageByTitle(pages, 'completely unrelated xyz')).toBeNull();
	});
});

describe('formatTimestampedBullet', () => {
	it('formats local YYYY-MM-DD HH:MM bullet', () => {
		expect(formatTimestampedBullet('  Buy milk  ', fixedNow)).toBe(
			'- [2026-12-03 14:25] Buy milk',
		);
	});
});

describe('executeVoiceAction', () => {
	it('creates a task in the active workspace with default status', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Task: ship voice inbox',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({
			ok: true,
			message: 'Task created: Ship voice inbox',
		});
		expect(deps.createTask).toHaveBeenCalledWith(
			expect.objectContaining({
				title: 'Ship voice inbox',
				status: 'created',
				status_id: 7,
				workspace_id: 42,
				is_daily_routine: false,
			}),
		);
	});

	it('creates a scheduled routine when a time expression is present', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Напомни через час проверить билд',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({ ok: true, message: 'Рутина создана' });
		expect(deps.createScheduledRoutine).toHaveBeenCalledWith(
			expect.objectContaining({
				title: 'Проверить билд',
				scheduled_date: '2026-12-03',
				scheduled_time: '15:25',
				workspace_id: 42,
			}),
		);
		expect(deps.createDailyTask).not.toHaveBeenCalled();
	});

	it('creates a plain daily routine when no time expression is present', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Routine: review PRs',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({ ok: true, message: 'Routine created' });
		expect(deps.createDailyTask).toHaveBeenCalledWith(
			expect.objectContaining({
				title: 'Review PRs',
				workspace_id: 42,
			}),
		);
		expect(deps.createScheduledRoutine).not.toHaveBeenCalled();
	});

	it('appends a timestamped bullet to a fuzzy-matched existing page without overwriting', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Запиши в страницу Идеи: сделать голосовой инбокс',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({ ok: true, message: 'Записано в «Идеи»' });
		expect(deps.appendToPage).toHaveBeenCalledWith(2, {
			markdown: '- [2026-12-03 14:25] сделать голосовой инбокс',
			workspace_id: 42,
		});
		expect(deps.createPage).not.toHaveBeenCalled();
	});

	it('returns an error when the requested page does not exist', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Add to page Nonexistent: hello',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({
			ok: false,
			message: 'Page "Nonexistent" not found',
		});
		expect(deps.appendToPage).not.toHaveBeenCalled();
	});

	it('appends to existing Quick Notes page for notes and fallback utterances', async () => {
		const deps = makeDeps();
		const res = await executeVoiceAction(
			'Remember: renew domain',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({ ok: true, message: 'Saved to Quick Notes' });
		expect(deps.appendToPage).toHaveBeenCalledWith(1, {
			markdown: '- [2026-12-03 14:25] renew domain',
			workspace_id: 42,
		});
		expect(deps.createPage).not.toHaveBeenCalled();
	});

	it('creates the default Quick Notes page if it does not exist yet', async () => {
		const deps = makeDeps({
			getPages: jest.fn(async () => [makePage(2, 'Идеи')]),
		});
		const res = await executeVoiceAction(
			'Запомни: купить кофе',
			'Quick Notes',
			deps,
		);
		expect(res).toEqual({ ok: true, message: 'Сохранено в Quick Notes' });
		expect(deps.createPage).toHaveBeenCalledWith({
			title: 'Quick Notes',
			type: 'plain',
			body: '- [2026-12-03 14:25] купить кофе\n',
		});
		expect(deps.appendToPage).not.toHaveBeenCalled();
	});
});
