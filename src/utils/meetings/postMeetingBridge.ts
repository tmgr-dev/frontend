import type {
	CreatePagePayload,
	Page,
	PageSummary,
	UpdatePagePayload,
} from '@/actions/tmgr/pages';
import type { Status } from '@/actions/tmgr/statuses';
import type { Task } from '@/actions/tmgr/tasks';
import type { Workspace } from '@/actions/tmgr/workspaces';
import { buildVoiceRoutineBody } from '@/manager/routinesClient';
import {
	parsePromiseUtterance,
	parseRoutineSchedule,
} from '@/manager/stt/promiseParser';
import type { ChatMessage, RoomInfo, RoomRef } from '@/manager/types';
import { pickDefaultStatusId } from '@/utils/defaultStatus';
import { flattenPages, type PageOption } from '@/utils/quickAddPage';
import type {
	InsightsActionItem,
	RecordingDetail,
	RecordingMeta,
} from './recorderApi';
import {
	formatDuration,
	formatModelBadge,
	transcriptToText,
} from './recorderFormat';
import { formatTimecode } from './transcriptParser';

export const BRIDGE_STATE_KEY = 'tmgr.meetings.postBridge.state.v1';
export const LAST_PAGE_TARGET_KEY =
	'tmgr.meetings.postBridge.lastPageTarget.v1';
export const AUTO_DIGEST_KEY = 'tmgr.meetings.postBridge.autoDigest.v1';

export const DEFAULT_HANDOFF_MAX_CHARS = 6000;

export interface SavedPageRef {
	pageId: number;
	workspaceId: number;
	parentId: number | null;
	slug?: string;
	title?: string;
	updatedAt: number;
}

export interface CreatedTaskRef {
	taskId: number;
	createdAt: number;
}

export interface CreatedPromiseRef {
	title: string;
	dueAtIso?: string;
	scheduled: boolean;
	createdAt: number;
}

export interface RecordingBridgeState {
	page?: SavedPageRef;
	pagesByWorkspace: Record<number, SavedPageRef>;
	tasks: Record<string, CreatedTaskRef>;
	promises: Record<string, CreatedPromiseRef>;
	digestCardId?: string;
	questionsCardId?: string;
}

export interface PageTargetChoice {
	workspaceId: number;
	parentId: number | null;
}

export interface MeetingDecisionOption {
	id: string;
	label: string;
	recommended?: boolean;
}

export interface MeetingDecisionFact {
	state: 'ok' | 'bad' | 'wait';
	text: string;
}

export interface MeetingDecisionPayload {
	key: string;
	title: string;
	context: string;
	question: string;
	facts: MeetingDecisionFact[];
	options: MeetingDecisionOption[];
	priority?: 'urgent' | 'high' | 'medium' | 'low';
}

export interface MeetingDecisionResult {
	id: string;
	fresh: boolean;
	outcome: string;
}

export interface PostMeetingBridgeDeps {
	now: () => Date;
	getWorkspaces: () => Promise<Workspace[]>;
	getCurrentWorkspaceId: () => Promise<number | undefined>;
	getStatuses: (workspaceId: number) => Promise<Status[]>;
	getPagesTree: (workspaceId: number) => Promise<PageSummary[]>;
	getPage: (pageId: number, workspaceId: number) => Promise<Page>;
	createPage: (
		payload: CreatePagePayload,
		workspaceId: number,
	) => Promise<Page>;
	updatePage: (
		pageId: number,
		payload: UpdatePagePayload,
		workspaceId: number,
	) => Promise<Page>;
	movePage: (
		pageId: number,
		parentId: number | null,
		workspaceId: number,
	) => Promise<Page>;
	createTask: (task: Partial<Task>) => Promise<{ id: number }>;
	createDailyTask: (task: Partial<Task>) => Promise<unknown>;
	createScheduledRoutine: (body: Record<string, unknown>) => Promise<unknown>;
	sendDecision: (
		input: MeetingDecisionPayload,
	) => Promise<MeetingDecisionResult>;
	listManagerRooms: () => Promise<RoomInfo[]>;
	sendManagerMessage: (room: RoomRef, bodyMd: string) => Promise<ChatMessage>;
}

const emptyState = (): RecordingBridgeState => ({
	pagesByWorkspace: {},
	tasks: {},
	promises: {},
});

const readJson = <T>(key: string): T | null => {
	try {
		const raw = localStorage.getItem(key);
		if (!raw) return null;
		return JSON.parse(raw) as T;
	} catch {
		return null;
	}
};

const writeJson = (key: string, value: unknown): void => {
	try {
		localStorage.setItem(key, JSON.stringify(value));
	} catch {
		return;
	}
};

export const readBridgeState = (recordingId: string): RecordingBridgeState => {
	const map = readJson<Record<string, RecordingBridgeState>>(BRIDGE_STATE_KEY);
	const entry = map?.[recordingId];
	if (!entry || typeof entry !== 'object') return emptyState();
	const pagesByWorkspace: Record<number, SavedPageRef> =
		entry.pagesByWorkspace && typeof entry.pagesByWorkspace === 'object'
			? { ...entry.pagesByWorkspace }
			: {};
	if (entry.page && !pagesByWorkspace[entry.page.workspaceId]) {
		pagesByWorkspace[entry.page.workspaceId] = entry.page;
	}
	return {
		page: entry.page,
		pagesByWorkspace,
		tasks: entry.tasks && typeof entry.tasks === 'object' ? entry.tasks : {},
		promises:
			entry.promises && typeof entry.promises === 'object'
				? entry.promises
				: {},
		digestCardId: entry.digestCardId,
		questionsCardId: entry.questionsCardId,
	};
};

export const writeBridgeState = (
	recordingId: string,
	state: RecordingBridgeState,
): void => {
	const map =
		readJson<Record<string, RecordingBridgeState>>(BRIDGE_STATE_KEY) ?? {};
	map[recordingId] = state;
	writeJson(BRIDGE_STATE_KEY, map);
};

const updateBridgeState = (
	recordingId: string,
	mutate: (current: RecordingBridgeState) => RecordingBridgeState,
): RecordingBridgeState => {
	const next = mutate(readBridgeState(recordingId));
	writeBridgeState(recordingId, next);
	return next;
};

export const readLastPageTarget = (): PageTargetChoice | null => {
	const saved = readJson<PageTargetChoice>(LAST_PAGE_TARGET_KEY);
	if (!saved || typeof saved.workspaceId !== 'number' || saved.workspaceId <= 0)
		return null;
	return {
		workspaceId: saved.workspaceId,
		parentId:
			typeof saved.parentId === 'number' && saved.parentId > 0
				? saved.parentId
				: null,
	};
};

export const writeLastPageTarget = (target: PageTargetChoice): void => {
	writeJson(LAST_PAGE_TARGET_KEY, {
		workspaceId: target.workspaceId,
		parentId: target.parentId ?? null,
	});
};

export const readAutoDigestEnabled = (): boolean => {
	try {
		return localStorage.getItem(AUTO_DIGEST_KEY) === '1';
	} catch {
		return false;
	}
};

export const writeAutoDigestEnabled = (enabled: boolean): void => {
	try {
		localStorage.setItem(AUTO_DIGEST_KEY, enabled ? '1' : '0');
	} catch {
		return;
	}
};

const oneLine = (text: string): string => text.replace(/\s+/g, ' ').trim();

const pad = (n: number): string => String(n).padStart(2, '0');

export const isoDate = (ms: number): string => {
	const d = new Date(ms);
	return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

export const formatDateTime = (ms: number): string => {
	const d = new Date(ms);
	return `${isoDate(ms)} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

export const actionItemKey = (
	item: Pick<InsightsActionItem, 'text' | 'owner' | 'startMs'>,
): string => {
	const normalizedText = oneLine(item.text).toLowerCase();
	const normalizedOwner = oneLine(item.owner ?? '').toLowerCase();
	return `${item.startMs ?? 'na'}:${normalizedOwner}:${normalizedText}`;
};

export const buildMeetingPageTitle = (
	meta: Pick<RecordingMeta, 'title' | 'startedAt'>,
): string => {
	const base = oneLine(meta.title) || 'Meeting';
	return `${base} (${isoDate(meta.startedAt)})`;
};

const formatActionItemLine = (item: InsightsActionItem): string => {
	const tc = item.startMs === null ? '' : `[${formatTimecode(item.startMs)}] `;
	const owner = item.owner?.trim() ? `**${oneLine(item.owner)}:** ` : '';
	return `- ${tc}${owner}${oneLine(item.text)}`;
};

export const buildMeetingPageMarkdown = (detail: RecordingDetail): string => {
	const parts: string[] = [];
	const metaLines = [
		`- **Date:** ${formatDateTime(detail.meta.startedAt)}`,
		`- **Duration:** ${formatDuration(detail.meta.durationMs)}`,
	];
	const sttModel = formatModelBadge(detail.meta.model);
	if (sttModel) metaLines.push(`- **STT model:** ${sttModel}`);
	if (detail.insights?.model?.trim()) {
		metaLines.push(`- **Insights model:** ${detail.insights.model.trim()}`);
	}
	parts.push(metaLines.join('\n'));

	const ins = detail.insights;
	if (ins) {
		if (ins.summary.trim()) {
			parts.push(`## Summary\n\n${ins.summary.trim()}`);
		}
		if (ins.decisions.length) {
			parts.push(
				`## Decisions\n\n${ins.decisions.map((d) => `- ${oneLine(d)}`).join('\n')}`,
			);
		}
		if (ins.actionItems.length) {
			parts.push(
				`## Action items\n\n${ins.actionItems.map(formatActionItemLine).join('\n')}`,
			);
		}
		if (ins.openQuestions.length) {
			parts.push(
				`## Open questions\n\n${ins.openQuestions.map((q) => `- ${oneLine(q)}`).join('\n')}`,
			);
		}
		if (ins.noteSections.length) {
			parts.push(
				`## Notes\n\n${ins.noteSections
					.map(
						(n) =>
							`- [${formatTimecode(n.tMs)}] **${oneLine(n.tag)}:** ${oneLine(n.text)}`,
					)
					.join('\n')}`,
			);
		}
	}

	if (detail.segments.length) {
		parts.push(`## Transcript\n\n${transcriptToText(detail.segments)}`);
	}

	return parts.join('\n\n');
};

const isNotFound = (error: unknown): boolean => {
	const status = (error as { response?: { status?: number } })?.response
		?.status;
	return status === 404;
};

const workspaceHeaders = (workspaceId: number) => ({
	headers: { 'X-Workspace-Id': String(workspaceId) },
});

const defaultDeps: PostMeetingBridgeDeps = {
	now: () => new Date(),
	getWorkspaces: async () => {
		const { getWorkspaces } = await import('@/actions/tmgr/workspaces');
		return getWorkspaces();
	},
	getCurrentWorkspaceId: async () => {
		const [{ default: store }, { getWorkspaces }] = await Promise.all([
			import('@/store'),
			import('@/actions/tmgr/workspaces'),
		]);
		const current = store.getters?.currentWorkspaceId as
			number | null | undefined;
		if (typeof current === 'number' && current > 0) return current;
		const list = await getWorkspaces();
		return (list.find((ws) => ws.is_default) ?? list[0])?.id;
	},
	getStatuses: async (workspaceId) => {
		const { getStatusesOfWorkspace } = await import('@/actions/tmgr/statuses');
		return getStatusesOfWorkspace(workspaceId);
	},
	getPagesTree: async (workspaceId) => {
		const { default: $axios } = await import('@/plugins/axios');
		const {
			data: { data },
		} = await $axios.get('pages/tree', workspaceHeaders(workspaceId));
		return Array.isArray(data) ? (data as PageSummary[]) : [];
	},
	getPage: async (pageId, workspaceId) => {
		const { default: $axios } = await import('@/plugins/axios');
		const {
			data: { data },
		} = await $axios.get(`pages/${pageId}`, workspaceHeaders(workspaceId));
		return data as Page;
	},
	createPage: async (payload, workspaceId) => {
		const [{ default: $axios }, { invalidatePages }, { default: store }] =
			await Promise.all([
				import('@/plugins/axios'),
				import('@/actions/tmgr/pages'),
				import('@/store'),
			]);
		const {
			data: { data },
		} = await $axios.post('pages', payload, workspaceHeaders(workspaceId));
		invalidatePages();
		store.commit('pagesEvent', { type: 'page.local', page: null });
		return data as Page;
	},
	updatePage: async (pageId, payload, workspaceId) => {
		const [{ default: $axios }, { invalidatePages }, { default: store }] =
			await Promise.all([
				import('@/plugins/axios'),
				import('@/actions/tmgr/pages'),
				import('@/store'),
			]);
		const {
			data: { data },
		} = await $axios.patch(
			`pages/${pageId}`,
			payload,
			workspaceHeaders(workspaceId),
		);
		invalidatePages();
		store.commit('pagesEvent', { type: 'page.local', page: null });
		return data as Page;
	},
	movePage: async (pageId, parentId, workspaceId) => {
		const [{ default: $axios }, { invalidatePages }, { default: store }] =
			await Promise.all([
				import('@/plugins/axios'),
				import('@/actions/tmgr/pages'),
				import('@/store'),
			]);
		const {
			data: { data },
		} = await $axios.post(
			`pages/${pageId}/move`,
			{ parent_id: parentId, position: 0 },
			workspaceHeaders(workspaceId),
		);
		invalidatePages();
		store.commit('pagesEvent', { type: 'page.local', page: null });
		return data as Page;
	},
	createTask: async (task) => {
		const { createTask } = await import('@/actions/tmgr/tasks');
		const created = await createTask(task as Task);
		return { id: Number(created.id) };
	},
	createDailyTask: async (task) => {
		const { createDailyTask } = await import('@/actions/tmgr/daily-tasks');
		return createDailyTask(task as Task);
	},
	createScheduledRoutine: async (body) => {
		const [{ default: $axios }, { requestCache }, { ROUTINE_SNAPSHOTS }] =
			await Promise.all([
				import('@/plugins/axios'),
				import('@/utils/requestCache'),
				import('@/utils/routineSnapshotInvalidation'),
			]);
		const {
			data: { data },
		} = await $axios.post('daily-routines/tasks/recurring', body);
		requestCache.invalidate(ROUTINE_SNAPSHOTS);
		return data;
	},
	sendDecision: async (input) => {
		const { invoke } = await import('@tauri-apps/api/core');
		return invoke<MeetingDecisionResult>('recorder_send_decision', { input });
	},
	listManagerRooms: async () => {
		const { invoke } = await import('@tauri-apps/api/core');
		return invoke<RoomInfo[]>('recorder_manager_rooms');
	},
	sendManagerMessage: async (room, bodyMd) => {
		const { invoke } = await import('@tauri-apps/api/core');
		return invoke<ChatMessage>('recorder_manager_send', {
			params: { room, body_md: bodyMd },
		});
	},
};

export const loadPagesForWorkspace = async (
	workspaceId: number,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<PageOption[]> => {
	const deps = { ...defaultDeps, ...overrides };
	const pages = await deps.getPagesTree(workspaceId);
	return flattenPages(pages.filter((p) => !p.deleted_at));
};

export interface SaveMeetingPageResult {
	page: Page;
	updated: boolean;
	ref: SavedPageRef;
}

export const saveOrUpdateMeetingPage = async (
	detail: RecordingDetail,
	target: PageTargetChoice,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<SaveMeetingPageResult> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const title = buildMeetingPageTitle(detail.meta);
	const body = buildMeetingPageMarkdown(detail);
	const participants = [
		...new Set(
			detail.segments
				.map((s) => s.speaker)
				.filter((s): s is 'You' | 'Others' => Boolean(s)),
		),
	];
	const relatedTasks = Object.values(state.tasks).map((t) => t.taskId);
	const properties = {
		date: isoDate(detail.meta.startedAt),
		participants,
		related_tasks: relatedTasks,
	};

	const existing = state.pagesByWorkspace[target.workspaceId];
	if (existing) {
		try {
			const current = await deps.getPage(existing.pageId, target.workspaceId);
			let updated = await deps.updatePage(
				existing.pageId,
				{
					version: current.version,
					title,
					body,
					properties,
					summary: 'Updated from meeting recorder',
				},
				target.workspaceId,
			);
			const currentParent = updated.parent_id ?? null;
			if (target.parentId !== currentParent) {
				updated = await deps.movePage(
					existing.pageId,
					target.parentId,
					target.workspaceId,
				);
			}
			const resolvedParent =
				updated.parent_id !== undefined ? updated.parent_id : target.parentId;
			const ref: SavedPageRef = {
				pageId: updated.id,
				workspaceId: target.workspaceId,
				parentId: resolvedParent,
				slug: updated.slug,
				title: updated.title,
				updatedAt: deps.now().getTime(),
			};
			updateBridgeState(detail.meta.id, (curr) => ({
				...curr,
				page: ref,
				pagesByWorkspace: {
					...curr.pagesByWorkspace,
					[target.workspaceId]: ref,
				},
			}));
			writeLastPageTarget({
				workspaceId: target.workspaceId,
				parentId: resolvedParent,
			});
			return { page: updated, updated: true, ref };
		} catch (caught) {
			if (!isNotFound(caught)) throw caught;
		}
	}

	const created = await deps.createPage(
		{
			title,
			type: 'meeting',
			parent_id: target.parentId,
			body,
			properties,
		},
		target.workspaceId,
	);
	const ref: SavedPageRef = {
		pageId: created.id,
		workspaceId: target.workspaceId,
		parentId: target.parentId,
		slug: created.slug,
		title: created.title,
		updatedAt: deps.now().getTime(),
	};
	updateBridgeState(detail.meta.id, (curr) => ({
		...curr,
		page: ref,
		pagesByWorkspace: {
			...curr.pagesByWorkspace,
			[target.workspaceId]: ref,
		},
	}));
	writeLastPageTarget(target);
	return { page: created, updated: false, ref };
};

export interface CreateTaskFromItemResult {
	taskId: number;
	duplicate: boolean;
}

export const createTaskFromActionItem = async (
	detail: RecordingDetail,
	item: InsightsActionItem,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<CreateTaskFromItemResult> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const key = actionItemKey(item);
	if (state.tasks[key]) {
		return { taskId: state.tasks[key].taskId, duplicate: true };
	}

	const workspaceId = await deps.getCurrentWorkspaceId();
	if (!workspaceId) {
		throw new Error('No active workspace selected');
	}
	const statuses = await deps.getStatuses(workspaceId);
	const tc = item.startMs === null ? null : formatTimecode(item.startMs);
	const descLines = [
		`Source: meeting "${oneLine(detail.meta.title)}"${tc ? ` at ${tc}` : ''}`,
	];
	if (item.owner?.trim()) descLines.push(`Owner: ${oneLine(item.owner)}`);
	if (state.page) {
		descLines.push(
			`Meeting page: #${state.page.pageId}${state.page.title ? ` (${state.page.title})` : ''}`,
		);
	}

	const created = await deps.createTask({
		title: oneLine(item.text),
		description: descLines.join('\n'),
		workspace_id: workspaceId,
		status_id: pickDefaultStatusId(statuses),
		status: 'created',
		is_daily_routine: false,
	});
	updateBridgeState(detail.meta.id, (curr) => ({
		...curr,
		tasks: {
			...curr.tasks,
			[key]: { taskId: created.id, createdAt: deps.now().getTime() },
		},
	}));
	return { taskId: created.id, duplicate: false };
};

export interface CreatePromiseFromItemResult {
	title: string;
	dueAtIso?: string;
	scheduled: boolean;
	duplicate: boolean;
}

export const createPromiseFromActionItem = async (
	detail: RecordingDetail,
	item: InsightsActionItem,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<CreatePromiseFromItemResult> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const key = actionItemKey(item);
	if (state.promises[key]) {
		const existing = state.promises[key];
		return {
			title: existing.title,
			dueAtIso: existing.dueAtIso,
			scheduled: existing.scheduled,
			duplicate: true,
		};
	}

	const now = deps.now();
	const raw = oneLine(item.text);
	const workspaceId = await deps.getCurrentWorkspaceId();
	const parsed =
		parsePromiseUtterance(raw, now) ?? parseRoutineSchedule(raw, now);

	if (parsed) {
		await deps.createScheduledRoutine({
			...buildVoiceRoutineBody(parsed),
			...(workspaceId ? { workspace_id: workspaceId } : {}),
		});
	} else {
		await deps.createDailyTask({
			title: raw,
			workspace_id: workspaceId,
		});
	}

	const title = parsed?.title ?? raw;
	const ref: CreatedPromiseRef = {
		title,
		dueAtIso: parsed?.dueAtIso,
		scheduled: Boolean(parsed),
		createdAt: now.getTime(),
	};
	updateBridgeState(detail.meta.id, (curr) => ({
		...curr,
		promises: { ...curr.promises, [key]: ref },
	}));
	return {
		title: ref.title,
		dueAtIso: ref.dueAtIso,
		scheduled: ref.scheduled,
		duplicate: false,
	};
};

export interface DigestLabels {
	titlePrefix?: string;
	question?: string;
	optionApplyAll?: string;
	optionSavePage?: string;
	optionIgnore?: string;
}

export const buildMeetingDigestDecision = (
	detail: RecordingDetail,
	savedPage?: SavedPageRef | null,
	labels: DigestLabels = {},
): MeetingDecisionPayload => {
	const ins = detail.insights;
	const meetingTitle = oneLine(detail.meta.title) || 'Meeting';
	const sections: string[] = [];

	if (ins?.summary.trim()) {
		sections.push(`**Summary**\n${ins.summary.trim()}`);
	}
	if (ins?.decisions.length) {
		sections.push(
			`**Decisions**\n${ins.decisions
				.slice(0, 5)
				.map((d) => `- ${oneLine(d)}`)
				.join('\n')}`,
		);
	}
	if (ins?.actionItems.length) {
		const items = ins.actionItems.slice(0, 8).map(formatActionItemLine);
		if (ins.actionItems.length > 8) {
			items.push(`- …+${ins.actionItems.length - 8} more`);
		}
		sections.push(
			`**Action items (${ins.actionItems.length})**\n${items.join('\n')}`,
		);
	}
	if (ins?.openQuestions.length) {
		sections.push(
			`**Open questions (${ins.openQuestions.length})**\n${ins.openQuestions
				.slice(0, 5)
				.map((q) => `- ${oneLine(q)}`)
				.join('\n')}`,
		);
	}
	if (savedPage) {
		sections.push(
			`**Page:** #${savedPage.pageId}${savedPage.title ? ` — ${savedPage.title}` : ''}`,
		);
	}

	const facts: MeetingDecisionFact[] = [
		{
			state: 'ok',
			text: `Duration: ${formatDuration(detail.meta.durationMs)}`,
		},
		{
			state: ins?.actionItems.length ? 'wait' : 'ok',
			text: `Action items: ${ins?.actionItems.length ?? 0}`,
		},
		{
			state: ins?.openQuestions.length ? 'wait' : 'ok',
			text: `Open questions: ${ins?.openQuestions.length ?? 0}`,
		},
	];
	if (savedPage) {
		facts.push({ state: 'ok', text: `Saved to Page #${savedPage.pageId}` });
	}

	return {
		key: `meeting-digest:${detail.meta.id}`,
		title: `${labels.titlePrefix ?? 'Meeting digest'}: ${meetingTitle}`,
		context: sections.join('\n\n'),
		question:
			labels.question ??
			'How would you like to process these meeting outcomes?',
		facts,
		options: [
			{
				id: 'apply_all',
				label: labels.optionApplyAll ?? 'Apply all (Tasks + Page)',
				recommended: true,
			},
			{
				id: 'save_page',
				label: labels.optionSavePage ?? 'Save Page only',
				recommended: false,
			},
			{
				id: 'ignore',
				label: labels.optionIgnore ?? 'Ignore',
				recommended: false,
			},
		],
		priority: 'medium',
	};
};

export interface QuestionsDecisionLabels {
	titlePrefix?: string;
	question?: string;
	optionDiscuss?: string;
	optionDefer?: string;
	optionDismiss?: string;
}

export const buildOpenQuestionsDecision = (
	detail: RecordingDetail,
	savedPage?: SavedPageRef | null,
	labels: QuestionsDecisionLabels = {},
): MeetingDecisionPayload => {
	const questions = detail.insights?.openQuestions ?? [];
	const meetingTitle = oneLine(detail.meta.title) || 'Meeting';
	const lines = questions.map((q, idx) => `${idx + 1}. ${oneLine(q)}`);
	if (savedPage) {
		lines.push(
			'',
			`**Page:** #${savedPage.pageId}${savedPage.title ? ` — ${savedPage.title}` : ''}`,
		);
	}

	return {
		key: `meeting-questions:${detail.meta.id}`,
		title: `${labels.titlePrefix ?? 'Open questions'}: ${meetingTitle}`,
		context: lines.join('\n'),
		question:
			labels.question ??
			`Resolve ${questions.length} open question${questions.length === 1 ? '' : 's'} from this meeting?`,
		facts: [
			{
				state: 'wait',
				text: `Open questions: ${questions.length}`,
			},
			{ state: 'ok', text: `Date: ${isoDate(detail.meta.startedAt)}` },
		],
		options: [
			{
				id: 'discuss',
				label: labels.optionDiscuss ?? 'Follow up in chat',
				recommended: true,
			},
			{
				id: 'defer',
				label: labels.optionDefer ?? 'Defer to next meeting',
				recommended: false,
			},
			{
				id: 'dismiss',
				label: labels.optionDismiss ?? 'No action needed',
				recommended: false,
			},
		],
		priority: 'medium',
	};
};

export const sendMeetingDigestToDecisions = async (
	detail: RecordingDetail,
	labels?: DigestLabels,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<MeetingDecisionResult> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const payload = buildMeetingDigestDecision(detail, state.page, labels);
	const result = await deps.sendDecision(payload);
	updateBridgeState(detail.meta.id, (curr) => ({
		...curr,
		digestCardId: result.id,
	}));
	return result;
};

export const sendOpenQuestionsToDecisions = async (
	detail: RecordingDetail,
	labels?: QuestionsDecisionLabels,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<MeetingDecisionResult> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const payload = buildOpenQuestionsDecision(detail, state.page, labels);
	const result = await deps.sendDecision(payload);
	updateBridgeState(detail.meta.id, (curr) => ({
		...curr,
		questionsCardId: result.id,
	}));
	return result;
};

export const buildManagerChatHandoff = (
	detail: RecordingDetail,
	savedPage?: SavedPageRef | null,
	maxChars = DEFAULT_HANDOFF_MAX_CHARS,
): string => {
	const ins = detail.insights;
	const meetingTitle = oneLine(detail.meta.title) || 'Meeting';
	const parts: string[] = [
		`### Meeting handoff: ${meetingTitle}`,
		`Date: ${formatDateTime(detail.meta.startedAt)} · Duration: ${formatDuration(detail.meta.durationMs)}`,
	];

	if (savedPage) {
		parts.push(
			`Page: #${savedPage.pageId}${savedPage.title ? ` (${savedPage.title})` : ''}`,
		);
	}
	if (ins?.summary.trim()) {
		parts.push(`**Summary**\n${ins.summary.trim()}`);
	}
	if (ins?.decisions.length) {
		parts.push(
			`**Decisions**\n${ins.decisions.map((d) => `- ${oneLine(d)}`).join('\n')}`,
		);
	}
	if (ins?.actionItems.length) {
		parts.push(
			`**Action items**\n${ins.actionItems.map(formatActionItemLine).join('\n')}`,
		);
	}
	if (ins?.openQuestions.length) {
		parts.push(
			`**Open questions**\n${ins.openQuestions.map((q) => `- ${oneLine(q)}`).join('\n')}`,
		);
	}

	const full = parts.join('\n\n');
	if (full.length <= maxChars) return full;
	return `${full.slice(0, Math.max(0, maxChars - 1)).trimEnd()}…`;
};

export const sortManagerRooms = (rooms: RoomInfo[]): RoomInfo[] =>
	[...rooms].sort((a, b) => {
		const aSession = a.room.kind === 'session' ? 0 : 1;
		const bSession = b.room.kind === 'session' ? 0 : 1;
		if (aSession !== bSession) return aSession - bSession;
		const aLocal = a.local ? 0 : 1;
		const bLocal = b.local ? 0 : 1;
		if (aLocal !== bLocal) return aLocal - bLocal;
		return (b.last?.ts_ms ?? 0) - (a.last?.ts_ms ?? 0);
	});

export const listManagerChatRooms = async (
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<RoomInfo[]> => {
	const deps = { ...defaultDeps, ...overrides };
	const rooms = await deps.listManagerRooms();
	return sortManagerRooms(rooms);
};

export const sendMeetingToManagerChat = async (
	room: RoomRef,
	detail: RecordingDetail,
	overrides?: Partial<PostMeetingBridgeDeps>,
): Promise<ChatMessage> => {
	const deps = { ...defaultDeps, ...overrides };
	const state = readBridgeState(detail.meta.id);
	const bodyMd = buildManagerChatHandoff(detail, state.page);
	return deps.sendManagerMessage(room, bodyMd);
};
