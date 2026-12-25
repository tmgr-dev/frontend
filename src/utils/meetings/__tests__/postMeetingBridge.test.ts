import type { Page } from '@/actions/tmgr/pages';
import type { RoomInfo } from '@/manager/types';
import {
	actionItemKey,
	AUTO_DIGEST_KEY,
	BRIDGE_STATE_KEY,
	buildManagerChatHandoff,
	buildMeetingDigestDecision,
	buildMeetingPageMarkdown,
	buildMeetingPageTitle,
	buildOpenQuestionsDecision,
	createPromiseFromActionItem,
	createTaskFromActionItem,
	LAST_PAGE_TARGET_KEY,
	listManagerChatRooms,
	loadPagesForWorkspace,
	readAutoDigestEnabled,
	readBridgeState,
	readLastPageTarget,
	saveOrUpdateMeetingPage,
	sendMeetingDigestToDecisions,
	sendMeetingToManagerChat,
	sendOpenQuestionsToDecisions,
	sortManagerRooms,
	writeAutoDigestEnabled,
	type PostMeetingBridgeDeps,
} from '@/utils/meetings/postMeetingBridge';
import type { RecordingDetail } from '@/utils/meetings/recorderApi';

const makeDetail = (over: Partial<RecordingDetail> = {}): RecordingDetail => ({
	meta: {
		id: 'rec-42',
		title: 'Sprint Sync',
		startedAt: new Date(2026, 3, 15, 10, 30).getTime(),
		durationMs: 125_000,
		status: 'done',
		model: 'turbo',
		language: 'en',
		hasAudio: true,
		error: null,
		systemSilent: false,
		resumable: false,
		mutedRanges: [],
	},
	segments: [
		{ startMs: 5_000, endMs: 12_000, speaker: 'You', text: 'Let us ship v2.' },
		{
			startMs: 65_000,
			endMs: 72_000,
			speaker: 'Others',
			text: 'I will send the deck tomorrow at 10:00.',
		},
	],
	notes: [],
	insights: {
		generatedAt: 1_700_000_000_000,
		model: 'qwen-32b',
		source: 'local',
		remoteHost: null,
		language: 'en',
		summary: 'Aligned on v2 release scope and launch timeline.',
		decisions: ['Ship v2 on Friday', 'Keep feature flag on by default'],
		actionItems: [
			{ text: 'Send deck tomorrow at 10:00', owner: 'Ana', startMs: 65_000 },
			{ text: 'Prepare release checklist', owner: null, startMs: null },
		],
		openQuestions: ['Who owns billing migration?', 'Need security sign-off?'],
		noteSections: [{ tMs: 10_000, tag: 'task', text: 'Check CI quota' }],
	},
	insightsStale: false,
	...over,
});

const makePage = (over: Partial<Page> = {}): Page =>
	({
		id: 501,
		workspace_id: 7,
		title: 'Sprint Sync (2026-04-15)',
		slug: 'sprint-sync-2026-04-15',
		type: 'meeting',
		parent_id: 12,
		position: 0,
		pinned: false,
		body: '',
		properties: {},
		version: 1,
		author: { kind: 'user', id: 1, name: 'Me' },
		updated_by: { kind: 'user', id: 1, name: 'Me' },
		created_at: '2026-04-15T10:30:00Z',
		updated_at: '2026-04-15T10:35:00Z',
		backlinks: [],
		sections: [],
		...over,
	}) as Page;

const makeDeps = (
	over: Partial<PostMeetingBridgeDeps> = {},
): PostMeetingBridgeDeps => ({
	now: () => new Date(2026, 3, 15, 11, 0, 0),
	getWorkspaces: jest.fn().mockResolvedValue([]),
	getCurrentWorkspaceId: jest.fn().mockResolvedValue(7),
	getStatuses: jest
		.fn()
		.mockResolvedValue([{ id: 3, name: 'Todo', is_default: true }]),
	getPagesTree: jest.fn().mockResolvedValue([]),
	getPage: jest.fn().mockResolvedValue(makePage({ version: 2 })),
	createPage: jest.fn().mockResolvedValue(makePage()),
	updatePage: jest.fn().mockResolvedValue(makePage({ version: 3 })),
	movePage: jest
		.fn()
		.mockResolvedValue(makePage({ version: 4, parent_id: null })),
	createTask: jest.fn().mockResolvedValue({ id: 901 }),
	createDailyTask: jest.fn().mockResolvedValue({ id: 1 }),
	createScheduledRoutine: jest.fn().mockResolvedValue({ id: 2 }),
	sendDecision: jest
		.fn()
		.mockResolvedValue({ id: 'c_abc', fresh: true, outcome: 'created' }),
	listManagerRooms: jest.fn().mockResolvedValue([]),
	sendManagerMessage: jest.fn().mockResolvedValue({} as any),
	...over,
});

const createMemoryStorage = () => {
	const data = new Map<string, string>();
	return {
		getItem: (key: string) => data.get(key) ?? null,
		setItem: (key: string, value: string) => {
			data.set(key, String(value));
		},
		removeItem: (key: string) => {
			data.delete(key);
		},
		clear: () => {
			data.clear();
		},
	};
};

beforeEach(() => {
	Object.defineProperty(globalThis, 'localStorage', {
		value: createMemoryStorage(),
		configurable: true,
		writable: true,
	});
});

describe('postMeetingBridge', () => {
	describe('Page payload builder & idempotent save/update', () => {
		it('builds structured Markdown with metadata, insights, and full transcript', () => {
			const detail = makeDetail();
			const md = buildMeetingPageMarkdown(detail);

			expect(buildMeetingPageTitle(detail.meta)).toBe(
				'Sprint Sync (2026-04-15)',
			);
			expect(md).toContain('**Date:** 2026-04-15 10:30');
			expect(md).toContain('**Duration:** 02:05');
			expect(md).toContain('**STT model:** Whisper turbo');
			expect(md).toContain('**Insights model:** qwen-32b');
			expect(md).toContain('## Summary');
			expect(md).toContain('Aligned on v2 release scope');
			expect(md).toContain('## Decisions');
			expect(md).toContain('- Ship v2 on Friday');
			expect(md).toContain('## Action items');
			expect(md).toContain('- [01:05] **Ana:** Send deck tomorrow at 10:00');
			expect(md).toContain('## Open questions');
			expect(md).toContain('- Who owns billing migration?');
			expect(md).toContain('## Notes');
			expect(md).toContain('- [00:10] **task:** Check CI quota');
			expect(md).toContain('## Transcript');
			expect(md).toContain('[00:05] You: Let us ship v2.');
			expect(md).toContain(
				'[01:05] Others: I will send the deck tomorrow at 10:00.',
			);
		});

		it('creates on first save and updates the same page idempotently on re-save', async () => {
			const detail = makeDetail();
			const deps = makeDeps();

			const first = await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: 12 },
				deps,
			);
			expect(first.updated).toBe(false);
			expect(first.page.id).toBe(501);
			expect(deps.createPage).toHaveBeenCalledWith(
				expect.objectContaining({
					title: 'Sprint Sync (2026-04-15)',
					type: 'meeting',
					parent_id: 12,
				}),
				7,
			);
			expect(readLastPageTarget()).toEqual({ workspaceId: 7, parentId: 12 });

			const second = await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: 12 },
				deps,
			);
			expect(second.updated).toBe(true);
			expect(deps.createPage).toHaveBeenCalledTimes(1);
			expect(deps.getPage).toHaveBeenCalledWith(501, 7);
			expect(deps.updatePage).toHaveBeenCalledWith(
				501,
				expect.objectContaining({
					version: 2,
					title: 'Sprint Sync (2026-04-15)',
				}),
				7,
			);
		});

		it('falls back to createPage when previously saved page returns 404', async () => {
			const detail = makeDetail();
			const deps = makeDeps({
				getPage: jest.fn().mockRejectedValue({ response: { status: 404 } }),
				createPage: jest
					.fn()
					.mockResolvedValueOnce(makePage({ id: 501 }))
					.mockResolvedValueOnce(makePage({ id: 502 })),
			});

			await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: null },
				deps,
			);
			const recreated = await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: null },
				deps,
			);

			expect(recreated.updated).toBe(false);
			expect(recreated.page.id).toBe(502);
			expect(readBridgeState('rec-42').page?.pageId).toBe(502);
		});

		it('preserves per-workspace page refs across A -> B -> A saves and moves parent when changed', async () => {
			const detail = makeDetail();
			const deps = makeDeps({
				createPage: jest
					.fn()
					.mockResolvedValueOnce(
						makePage({ id: 501, workspace_id: 7, parent_id: 12 }),
					)
					.mockResolvedValueOnce(
						makePage({ id: 601, workspace_id: 8, parent_id: null }),
					),
				getPage: jest
					.fn()
					.mockResolvedValue(
						makePage({ id: 501, workspace_id: 7, parent_id: 12, version: 2 }),
					),
				updatePage: jest
					.fn()
					.mockResolvedValue(
						makePage({ id: 501, workspace_id: 7, parent_id: 12, version: 3 }),
					),
				movePage: jest
					.fn()
					.mockResolvedValue(
						makePage({ id: 501, workspace_id: 7, parent_id: null, version: 4 }),
					),
			});

			await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: 12 },
				deps,
			);
			await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 8, parentId: null },
				deps,
			);
			const backToA = await saveOrUpdateMeetingPage(
				detail,
				{ workspaceId: 7, parentId: null },
				deps,
			);

			expect(backToA.updated).toBe(true);
			expect(backToA.page.id).toBe(501);
			expect(deps.createPage).toHaveBeenCalledTimes(2);
			expect(deps.movePage).toHaveBeenCalledWith(501, null, 7);
			expect(readLastPageTarget()).toEqual({ workspaceId: 7, parentId: null });
		});

		it('loads flattened non-deleted pages for a chosen workspace', async () => {
			const deps = makeDeps({
				getPagesTree: jest.fn().mockResolvedValue([
					{
						id: 1,
						title: 'Meetings',
						slug: 'meetings',
						type: 'plain',
						parent_id: null,
						position: 0,
						pinned: false,
						updated_at: '',
					},
					{
						id: 2,
						title: 'Q2',
						slug: 'q2',
						type: 'plain',
						parent_id: 1,
						position: 0,
						pinned: false,
						updated_at: '',
					},
					{
						id: 3,
						title: 'Deleted',
						slug: 'del',
						type: 'plain',
						parent_id: null,
						position: 1,
						pinned: false,
						updated_at: '',
						deleted_at: '2026-04-01',
					},
				]),
			});

			const options = await loadPagesForWorkspace(9, deps);
			expect(deps.getPagesTree).toHaveBeenCalledWith(9);
			expect(options).toEqual([
				{ id: 1, title: 'Meetings', depth: 0 },
				{ id: 2, title: 'Q2', depth: 1 },
			]);
		});
	});

	describe('Action Item -> Task & Promise creation', () => {
		it('creates a task with timecode/context and prevents duplicate clicks', async () => {
			const detail = makeDetail();
			const item = detail.insights!.actionItems[0];
			const deps = makeDeps();

			const first = await createTaskFromActionItem(detail, item, deps);
			expect(first).toEqual({ taskId: 901, duplicate: false });
			expect(deps.createTask).toHaveBeenCalledWith(
				expect.objectContaining({
					title: 'Send deck tomorrow at 10:00',
					workspace_id: 7,
					status_id: 3,
					status: 'created',
					is_daily_routine: false,
				}),
			);
			const desc = (deps.createTask as jest.Mock).mock.calls[0][0]
				.description as string;
			expect(desc).toContain('Sprint Sync');
			expect(desc).toContain('01:05');
			expect(desc).toContain('Ana');

			const second = await createTaskFromActionItem(detail, item, deps);
			expect(second).toEqual({ taskId: 901, duplicate: true });
			expect(deps.createTask).toHaveBeenCalledTimes(1);
		});

		it('preserves both task and promise state when triggered concurrently', async () => {
			const detail = makeDetail();
			const item = detail.insights!.actionItems[0];
			const deps = makeDeps();

			await Promise.all([
				createTaskFromActionItem(detail, item, deps),
				createPromiseFromActionItem(detail, item, deps),
			]);

			const state = readBridgeState('rec-42');
			const key = actionItemKey(item);
			expect(state.tasks[key]?.taskId).toBe(901);
			expect(state.promises[key]?.scheduled).toBe(true);
		});

		it('creates a scheduled routine when a deadline is parsed and falls back to daily task otherwise', async () => {
			const detail = makeDetail();
			const deps = makeDeps();

			const scheduled = await createPromiseFromActionItem(
				detail,
				detail.insights!.actionItems[0],
				deps,
			);
			expect(scheduled.scheduled).toBe(true);
			expect(scheduled.dueAtIso).toBe('2026-04-16T10:00:00');
			expect(deps.createScheduledRoutine).toHaveBeenCalledWith(
				expect.objectContaining({
					scheduled_date: '2026-04-16',
					scheduled_time: '10:00',
					workspace_id: 7,
				}),
			);

			const dup = await createPromiseFromActionItem(
				detail,
				detail.insights!.actionItems[0],
				deps,
			);
			expect(dup.duplicate).toBe(true);
			expect(deps.createScheduledRoutine).toHaveBeenCalledTimes(1);

			const unscheduled = await createPromiseFromActionItem(
				detail,
				detail.insights!.actionItems[1],
				deps,
			);
			expect(unscheduled.scheduled).toBe(false);
			expect(deps.createDailyTask).toHaveBeenCalledWith({
				title: 'Prepare release checklist',
				workspace_id: 7,
			});
		});

		it('produces order-independent stable action item keys', () => {
			expect(
				actionItemKey({ text: '  Ship   v2 ', owner: 'Ana', startMs: 1000 }),
			).toBe('1000:ana:ship v2');
		});
	});

	describe('Single digest Decisions cards', () => {
		it('builds a single digest card with stable key and 3 options', async () => {
			const detail = makeDetail();
			const payload = buildMeetingDigestDecision(detail, {
				pageId: 501,
				workspaceId: 7,
				parentId: null,
				title: 'Sprint Sync (2026-04-15)',
				updatedAt: 1,
			});

			expect(payload.key).toBe('meeting-digest:rec-42');
			expect(payload.title).toContain('Sprint Sync');
			expect(payload.context).toContain('Action items (2)');
			expect(payload.context).toContain('Open questions (2)');
			expect(payload.context).toContain('#501');
			expect(payload.options.map((o) => o.id)).toEqual([
				'apply_all',
				'save_page',
				'ignore',
			]);

			const deps = makeDeps();
			const res = await sendMeetingDigestToDecisions(detail, undefined, deps);
			expect(res.id).toBe('c_abc');
			expect(deps.sendDecision).toHaveBeenCalledTimes(1);
			expect(readBridgeState('rec-42').digestCardId).toBe('c_abc');
		});

		it('bundles all open questions into one single Decisions card', async () => {
			const detail = makeDetail();
			const payload = buildOpenQuestionsDecision(detail);

			expect(payload.key).toBe('meeting-questions:rec-42');
			expect(payload.context).toContain('1. Who owns billing migration?');
			expect(payload.context).toContain('2. Need security sign-off?');

			const deps = makeDeps();
			await sendOpenQuestionsToDecisions(detail, undefined, deps);
			expect(deps.sendDecision).toHaveBeenCalledTimes(1);
			expect(readBridgeState('rec-42').questionsCardId).toBe('c_abc');
		});

		it('defaults auto-digest toggle to false', () => {
			expect(readAutoDigestEnabled()).toBe(false);
			writeAutoDigestEnabled(true);
			expect(localStorage.getItem(AUTO_DIGEST_KEY)).toBe('1');
			expect(readAutoDigestEnabled()).toBe(true);
		});
	});

	describe('Manager Chat handoff', () => {
		it('formats bounded handoff including saved page reference', () => {
			const detail = makeDetail();
			const full = buildManagerChatHandoff(detail, {
				pageId: 501,
				workspaceId: 7,
				parentId: null,
				title: 'Sprint Sync (2026-04-15)',
				updatedAt: 1,
			});

			expect(full).toContain('### Meeting handoff: Sprint Sync');
			expect(full).toContain('Page: #501 (Sprint Sync (2026-04-15))');
			expect(full).toContain('**Summary**');
			expect(full).toContain('**Decisions**');
			expect(full).toContain('**Action items**');
			expect(full).toContain('**Open questions**');

			const bounded = buildManagerChatHandoff(detail, null, 80);
			expect(bounded.length).toBeLessThanOrEqual(80);
			expect(bounded.endsWith('…')).toBe(true);
		});

		it('sorts session rooms first, local before remote, and sends handoff', async () => {
			const rooms: RoomInfo[] = [
				{
					room: { kind: 'manager', machine: 'm1' },
					title: 'Manager',
					local: true,
					last: { ts_ms: 300 } as RoomInfo['last'],
				},
				{
					room: { kind: 'session', machine: 'm2', session: 's2' },
					title: 'Remote Session',
					local: false,
					last: { ts_ms: 500 } as RoomInfo['last'],
				},
				{
					room: { kind: 'session', machine: 'm1', session: 's1' },
					title: 'Local Session',
					local: true,
					last: { ts_ms: 100 } as RoomInfo['last'],
				},
			];
			const sorted = sortManagerRooms(rooms);
			expect(sorted.map((r) => r.title)).toEqual([
				'Local Session',
				'Remote Session',
				'Manager',
			]);

			const deps = makeDeps({
				listManagerRooms: jest.fn().mockResolvedValue(rooms),
			});
			const listed = await listManagerChatRooms(deps);
			expect(listed[0].title).toBe('Local Session');

			await sendMeetingToManagerChat(listed[0].room, makeDetail(), deps);
			expect(deps.sendManagerMessage).toHaveBeenCalledWith(
				listed[0].room,
				expect.stringContaining('### Meeting handoff: Sprint Sync'),
			);
		});
	});

	it('handles corrupted localStorage gracefully', () => {
		localStorage.setItem(BRIDGE_STATE_KEY, '{bad');
		localStorage.setItem(LAST_PAGE_TARGET_KEY, '{bad');
		expect(readBridgeState('rec-42')).toEqual({
			pagesByWorkspace: {},
			tasks: {},
			promises: {},
		});
		expect(readLastPageTarget()).toBeNull();
	});
});
