import type { PageSearchHit } from '@/actions/tmgr/pages';
import type { Task } from '@/actions/tmgr/tasks';
import type { CardView } from '@/decisions/types';
import {
	extractBriefKeywords,
	fetchPreMeetingBrief,
	formatPreMeetingBriefMarkdown,
	MAX_BRIEF_ITEMS_PER_GROUP,
	scoreBriefMatch,
	selectManagerChatSession,
} from '@/utils/meetings/preMeetingBrief';

const makeTask = (overrides: Partial<Task> = {}): Task =>
	({
		id: 1,
		approximately_time: 0,
		assignees: [],
		category: { id: 1, title: 'Backend', code: 'BE' },
		title: 'Default task',
		status: 'In Progress',
		description: '',
		description_json: null,
		common_time: 0,
		is_daily_routine: false,
		order: 0,
		start_time: 0,
		status_id: 1,
		user: { id: 1, name: 'Alice' },
		user_id: 1,
		updated_at: '2026-12-20T10:00:00Z',
		...overrides,
	}) as Task;

const makePage = (overrides: Partial<PageSearchHit> = {}): PageSearchHit => ({
	id: 10,
	slug: 'auth-sync',
	title: 'Auth refactor sync notes',
	type: 'meeting',
	snippet: 'Discussed token refresh and rollout.',
	updated_at: '2026-12-22T12:00:00Z',
	...overrides,
});

const makeDecision = (overrides: Partial<CardView> = {}): CardView =>
	({
		id: 'card-1',
		created_ms: Date.parse('2026-12-21T09:00:00Z'),
		updated_ms: Date.parse('2026-12-22T09:00:00Z'),
		state: 'open',
		session_gone: false,
		can_reply: true,
		listening: true,
		unpicked: false,
		messages: [],
		source: { agent: 'codex', title: 'Auth migration' },
		kind: 'decision',
		blocking: false,
		title: 'Approve Auth refactor rollout plan',
		context: 'Need confirmation on token TTL.',
		question: 'Ship with 1h TTL?',
		facts: [],
		options: [],
		diffs: [],
		patches: [],
		checks: [],
		links: {},
		reply_via: 'mcp',
		priority: 'medium',
		withdrawn: null,
		...overrides,
	}) as CardView;

describe('extractBriefKeywords', () => {
	it('extracts lowercase EN + RU keywords and removes stop words', () => {
		expect(
			extractBriefKeywords('Weekly Auth Refactor sync with Петя и созвон'),
		).toEqual(['auth', 'refactor', 'петя']);
	});

	it('deduplicates keywords preserving order', () => {
		expect(extractBriefKeywords('Sprint Auth sprint AUTH')).toEqual([
			'sprint',
			'auth',
		]);
	});

	it('falls back to original tokens when all words are stop words', () => {
		expect(extractBriefKeywords('Weekly sync')).toEqual(['weekly', 'sync']);
		expect(extractBriefKeywords('Созвон встреча')).toEqual([
			'созвон',
			'встреча',
		]);
	});

	it('returns empty list for blank or punctuation-only input', () => {
		expect(extractBriefKeywords('   ---  ')).toEqual([]);
	});
});

describe('scoreBriefMatch', () => {
	it('ranks exact phrase and title matches above body-only matches', () => {
		const keywords = extractBriefKeywords('Auth refactor');
		const titleExact = scoreBriefMatch(
			'Auth refactor rollout',
			'',
			'Auth refactor',
			keywords,
		);
		const bodyOnly = scoreBriefMatch(
			'Backend cleanup',
			'Related to auth refactor',
			'Auth refactor',
			keywords,
		);
		expect(titleExact).toBeGreaterThan(bodyOnly);
		expect(bodyOnly).toBeGreaterThan(0);
	});

	it('matches inflected Russian names and nouns via Cyrillic stem prefix', () => {
		const keywords = extractBriefKeywords('Петя');
		const score = scoreBriefMatch(
			'Обещал Пете прислать логи',
			'',
			'Петя',
			keywords,
		);
		expect(score).toBeGreaterThan(0);
	});
});

describe('fetchPreMeetingBrief', () => {
	it('caps each group to 5 items sorted by relevance and recency', async () => {
		const tasks: Task[] = Array.from({ length: 8 }, (_, idx) =>
			makeTask({
				id: idx + 1,
				title: idx === 7 ? 'Auth refactor exact match' : `Auth task ${idx + 1}`,
				updated_at: `2026-12-${String(10 + idx).padStart(2, '0')}T10:00:00Z`,
			}),
		);
		const pages: PageSearchHit[] = Array.from({ length: 7 }, (_, idx) =>
			makePage({
				id: idx + 100,
				slug: `page-${idx + 1}`,
				title: idx === 6 ? 'Auth refactor notes' : `Auth note ${idx + 1}`,
				updated_at: `2026-12-${String(10 + idx).padStart(2, '0')}T10:00:00Z`,
			}),
		);
		const decisions: CardView[] = Array.from({ length: 7 }, (_, idx) =>
			makeDecision({
				id: `d-${idx + 1}`,
				title:
					idx === 5 ? 'Auth refactor decision' : `Auth question ${idx + 1}`,
				updated_ms: Date.parse(
					`2026-12-${String(10 + idx).padStart(2, '0')}T10:00:00Z`,
				),
			}),
		);

		const brief = await fetchPreMeetingBrief('Auth refactor', {
			workspaceCode: 'tmgr',
			deps: {
				fetchOpenTasks: async () => tasks,
				searchPages: async () => pages,
				fetchDecisions: async () => decisions,
			},
		});

		expect(brief.warnings).toEqual([]);
		expect(brief.tasks).toHaveLength(MAX_BRIEF_ITEMS_PER_GROUP);
		expect(brief.tasks[0].title).toBe('Auth refactor exact match');
		expect(brief.tasks[0].route).toBe('/tmgr/tasks/8');

		expect(brief.pages).toHaveLength(MAX_BRIEF_ITEMS_PER_GROUP);
		expect(brief.pages[0].title).toBe('Auth refactor notes');
		expect(brief.pages[0].route).toBe('/tmgr/pages/page-7');

		expect(brief.promises).toHaveLength(MAX_BRIEF_ITEMS_PER_GROUP);
		expect(brief.promises[0].title).toBe('Auth refactor decision');
	});

	it('routes promise/waiting/blocked tasks to promises group and filters closed tasks and withdrawn decisions', async () => {
		const brief = await fetchPreMeetingBrief('Петя', {
			workspaceCode: 'team',
			deps: {
				fetchOpenTasks: async () => [
					makeTask({
						id: 1,
						title: 'Синхронизация с Петей по API',
						status: 'In Progress',
					}),
					makeTask({
						id: 2,
						title: 'Обещал Пете прислать логи',
						category: { id: 2, title: 'Promises', code: 'PR' },
						status: 'Open',
					}),
					makeTask({
						id: 3,
						title: 'Ревью PR для Пети',
						blocked: true,
						blocked_reason: 'Ждём ответ Пети',
					}),
					makeTask({
						id: 4,
						title: 'Старая задача Пети',
						status: 'Done',
					}),
				],
				searchPages: async () => [],
				fetchDecisions: async () => [
					makeDecision({
						id: 'open-1',
						title: 'Подтвердить дедлайн с Петей',
						state: 'open',
					}),
					makeDecision({
						id: 'closed-1',
						title: 'Закрытое решение с Петей',
						state: 'answered',
					}),
					makeDecision({
						id: 'withdrawn-1',
						title: 'Отозванное решение с Петей',
						state: 'open',
						withdrawn: { reason: 'superseded', at_ms: 1 },
					}),
				],
			},
		});

		expect(brief.tasks.map((task) => task.id)).toEqual([1]);
		expect(brief.promises.map((item) => item.kind).sort()).toEqual([
			'decision',
			'promise',
			'waiting',
		]);
		expect(brief.promises.map((item) => item.id)).toContain('decision-open-1');
		expect(brief.promises.map((item) => item.id)).not.toContain(
			'decision-closed-1',
		);
		expect(brief.promises.map((item) => item.id)).not.toContain(
			'decision-withdrawn-1',
		);
	});

	it('handles partial API failures gracefully and reports warnings', async () => {
		const brief = await fetchPreMeetingBrief('Auth', {
			workspaceCode: 'tmgr',
			deps: {
				fetchOpenTasks: async () => {
					throw new Error('tasks offline');
				},
				searchPages: async () => [makePage({ id: 20, title: 'Auth notes' })],
				fetchDecisions: async () => {
					throw new Error('decisions unavailable');
				},
			},
		});

		expect(brief.warnings).toEqual(['tasks', 'decisions']);
		expect(brief.tasks).toEqual([]);
		expect(brief.promises).toEqual([]);
		expect(brief.pages).toHaveLength(1);
		expect(brief.pages[0].title).toBe('Auth notes');
	});

	it('aborts cleanly when signal is already aborted', async () => {
		const controller = new AbortController();
		controller.abort();

		await expect(
			fetchPreMeetingBrief('Auth', { signal: controller.signal }),
		).rejects.toMatchObject({ name: 'AbortError' });
	});

	it('aborts immediately mid-flight even when a source promise hangs', async () => {
		const controller = new AbortController();
		const hanging = new Promise<never>(() => undefined);
		const promise = fetchPreMeetingBrief('Auth', {
			signal: controller.signal,
			deps: {
				fetchOpenTasks: () => hanging,
				searchPages: () => hanging,
				fetchDecisions: () => hanging,
			},
		});
		controller.abort();
		await expect(promise).rejects.toMatchObject({ name: 'AbortError' });
	});

	it('throws when all sources fail instead of returning a silent empty brief', async () => {
		await expect(
			fetchPreMeetingBrief('Auth', {
				deps: {
					fetchOpenTasks: async () => {
						throw new Error('tasks down');
					},
					searchPages: async () => {
						throw new Error('pages down');
					},
					fetchDecisions: async () => {
						throw new Error('decisions down');
					},
				},
			}),
		).rejects.toThrow('Could not load pre-meeting brief from any source');
	});

	it('warns when a subrequest fails even if another subrequest for the same source succeeds', async () => {
		let calls = 0;
		const brief = await fetchPreMeetingBrief('Auth refactor', {
			deps: {
				fetchOpenTasks: async (search) => {
					calls += 1;
					if (!search) throw new Error('full list timeout');
					return [makeTask({ id: 5, title: 'Auth refactor task' })];
				},
				searchPages: async () => [],
				fetchDecisions: async () => [],
			},
		});

		expect(calls).toBe(2);
		expect(brief.warnings).toContain('tasks');
		expect(brief.tasks.map((t) => t.id)).toEqual([5]);
	});
});

describe('selectManagerChatSession', () => {
	it('selects the most recent manager session and ignores non-manager rooms', () => {
		const selected = selectManagerChatSession([
			{
				id: 'plugin-1',
				title: 'Plugin room',
				room: { kind: 'plugin', machine: 'm1' },
				lastTsMs: 999,
				isManager: false,
			},
			{
				id: 'mgr-old',
				title: 'Older Manager',
				room: { kind: 'manager', machine: 'm1' },
				lastTsMs: 100,
				isManager: true,
			},
			{
				id: 'mgr-new',
				title: 'Active Manager',
				room: { kind: 'manager', machine: 'm1' },
				lastTsMs: 500,
				isManager: true,
			},
		]);
		expect(selected?.id).toBe('mgr-new');
		expect(
			selectManagerChatSession([
				{
					id: 'plugin-only',
					title: 'Plugin room',
					room: { kind: 'plugin', machine: 'm1' },
					lastTsMs: 999,
					isManager: false,
				},
			]),
		).toBeNull();
	});
});

describe('formatPreMeetingBriefMarkdown', () => {
	it('formats populated groups cleanly in Markdown', () => {
		const md = formatPreMeetingBriefMarkdown({
			topic: 'Auth refactor',
			keywords: ['auth', 'refactor'],
			tasks: [
				{
					id: 1,
					title: 'Migrate OAuth tokens',
					status: 'In Progress',
					category: 'Backend',
					blocked: false,
					blockedReason: null,
					snippet: '',
					updatedAt: null,
					route: '/tmgr/tasks/1',
					score: 10,
				},
			],
			pages: [
				{
					id: 10,
					slug: 'auth-notes',
					title: 'Auth sync 2026-12-20',
					type: 'meeting',
					snippet: 'Agreed on 1h TTL',
					updatedAt: null,
					route: '/tmgr/pages/auth-notes',
					score: 9,
				},
			],
			promises: [
				{
					id: 'task-2',
					kind: 'promise',
					title: 'Send logs to Petya',
					detail: 'Due tomorrow',
					status: 'Open',
					updatedAt: null,
					route: '/tmgr/tasks/2',
					score: 8,
				},
			],
			warnings: [],
			generatedAt: 1,
		});

		expect(md).toContain('## Pre-Meeting Brief: Auth refactor');
		expect(md).toContain('### Open Tasks');
		expect(md).toContain('- Migrate OAuth tokens (Backend · In Progress)');
		expect(md).toContain('### Past Pages');
		expect(md).toContain('- [meeting] Auth sync 2026-12-20 — Agreed on 1h TTL');
		expect(md).toContain('### Promises & Waiting');
		expect(md).toContain('- [Promise] Send logs to Petya — Due tomorrow');
	});

	it('formats empty brief with empty label', () => {
		const md = formatPreMeetingBriefMarkdown({
			topic: 'Unknown',
			keywords: ['unknown'],
			tasks: [],
			pages: [],
			promises: [],
			warnings: [],
			generatedAt: 1,
		});
		expect(md).toContain('## Pre-Meeting Brief: Unknown');
		expect(md).toContain('No matching tasks, pages, or promises found.');
	});
});
