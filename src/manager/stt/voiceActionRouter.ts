import type {
	AppendPagePayload,
	CreatePagePayload,
	Page,
	PageSummary,
} from '@/actions/tmgr/pages';
import type { Status } from '@/actions/tmgr/statuses';
import type { Task } from '@/actions/tmgr/tasks';
import { pickDefaultStatusId } from '@/utils/defaultStatus';
import { buildVoiceRoutineBody } from '../routinesClient';
import { parsePromiseUtterance, parseRoutineSchedule } from './promiseParser';

export type VoiceActionLang = 'ru' | 'en';

export type VoiceAction =
	| { kind: 'task'; title: string; lang: VoiceActionLang }
	| { kind: 'routine'; title: string; raw: string; lang: VoiceActionLang }
	| {
			kind: 'page_append';
			pageQuery: string;
			text: string;
			lang: VoiceActionLang;
	  }
	| { kind: 'note'; pageQuery: string; text: string; lang: VoiceActionLang };

export interface VoiceActionExecutionResult {
	ok: boolean;
	message: string;
}

export interface PageLike {
	id: number;
	title: string;
	deleted_at?: string | null;
}

export interface VoiceActionDeps {
	now: () => Date;
	getWorkspaceId: () => Promise<number | undefined>;
	getStatuses: (workspaceId: number) => Promise<Status[]>;
	createTask: (task: Task) => Promise<unknown>;
	createDailyTask: (task: Task) => Promise<unknown>;
	createScheduledRoutine: (body: Record<string, unknown>) => Promise<unknown>;
	getPages: () => Promise<PageSummary[]>;
	appendToPage: (id: number, payload: AppendPagePayload) => Promise<Page>;
	createPage: (payload: CreatePagePayload) => Promise<Page>;
}

const DEFAULT_NOTES_PAGE = 'Quick Notes';
const SHORT_TITLE_LIMIT = 36;
const MIN_FUZZY_SCORE = 0.6;

const RU_PAGE_PREFIX =
	/^(?:запиши|добавь|сохрани|допиши)\s+(?:в|на)\s+(?:страницу|странице|заметку|заметке|документ)\s+(.+)$/i;
const EN_PAGE_PREFIX =
	/^(?:add|append|write|save|note)\s+(?:to|into|on)\s+(?:the\s+)?page\s+(.+)$/i;

const RU_TASK_PATTERNS = [
	/^(?:создай|добавь|новая|поставь|сделай)\s+задачу\s*[:—–,-]?\s*(.+)$/i,
	/^задача\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];
const EN_TASK_PATTERNS = [
	/^(?:create|add|new)\s+(?:a\s+)?task\s*[:—–,-]?\s*(.+)$/i,
	/^task\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];

const RU_ROUTINE_PATTERNS = [
	/^(?:создай|добавь|новая)?\s*рутин[ау]\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
	/^напомни(?:ть)?(?:\s+мне)?\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
	/^напоминание\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];
const EN_ROUTINE_PATTERNS = [
	/^(?:create|add|new)?\s*routine\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
	/^remind\s+me(?:\s+to)?\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
	/^reminder\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];

const RU_NOTE_PATTERNS = [
	/^(?:запомни|быстрая\s+заметка|заметка|запиши)\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];
const EN_NOTE_PATTERNS = [
	/^(?:remember|quick\s+note|note)\s*(?:[:—–,-]\s*|\s+)(.+)$/i,
];

const detectLang = (text: string): VoiceActionLang =>
	/[а-яё]/i.test(text) ? 'ru' : 'en';

const cleanSpaces = (text: string): string => text.replace(/\s+/g, ' ').trim();

const capitalise = (text: string): string =>
	text ? text.charAt(0).toUpperCase() + text.slice(1) : '';

const stripQuotes = (text: string): string =>
	text
		.trim()
		.replace(/^[«"'„“]+|[»"'„“]+$/g, '')
		.trim();

const splitPageTarget = (
	rest: string,
): { pageQuery: string; text: string } | null => {
	const quoted = /^[«"'„“]([^»"'„“]+)[»"'„“]\s*[:—–,.-]?\s*(.+)$/.exec(rest);
	if (quoted) {
		const pageQuery = cleanSpaces(quoted[1]);
		const text = cleanSpaces(quoted[2]);
		if (pageQuery && text) return { pageQuery, text };
	}

	const delimited = /^([^:—–,.-]+?)\s*[:—–,.-]\s*(.+)$/.exec(rest);
	if (delimited) {
		const pageQuery = stripQuotes(cleanSpaces(delimited[1]));
		const text = cleanSpaces(delimited[2]);
		if (pageQuery && text) return { pageQuery, text };
	}

	const words = cleanSpaces(rest).split(' ');
	if (words.length >= 2) {
		const pageQuery = stripQuotes(words[0]);
		const text = words.slice(1).join(' ').trim();
		if (pageQuery && text) return { pageQuery, text };
	}

	return null;
};

const matchFirst = (text: string, patterns: RegExp[]): string | null => {
	for (const re of patterns) {
		const m = re.exec(text);
		if (m && m[1]) {
			const body = cleanSpaces(m[1]);
			if (body) return body;
		}
	}
	return null;
};

export const parseVoiceAction = (
	transcript: string,
	defaultPage = DEFAULT_NOTES_PAGE,
	now: Date = new Date(),
): VoiceAction | null => {
	const cleaned = cleanSpaces(transcript);
	if (!cleaned) return null;

	const lang = detectLang(cleaned);
	const resolvedDefaultPage = cleanSpaces(defaultPage) || DEFAULT_NOTES_PAGE;

	const ruPage = RU_PAGE_PREFIX.exec(cleaned);
	if (ruPage?.[1]) {
		const split = splitPageTarget(ruPage[1]);
		if (split) {
			return {
				kind: 'page_append',
				pageQuery: split.pageQuery,
				text: split.text,
				lang: 'ru',
			};
		}
	}

	const enPage = EN_PAGE_PREFIX.exec(cleaned);
	if (enPage?.[1]) {
		const split = splitPageTarget(enPage[1]);
		if (split) {
			return {
				kind: 'page_append',
				pageQuery: split.pageQuery,
				text: split.text,
				lang: 'en',
			};
		}
	}

	const ruTask = matchFirst(cleaned, RU_TASK_PATTERNS);
	if (ruTask) {
		return { kind: 'task', title: capitalise(ruTask), lang: 'ru' };
	}
	const enTask = matchFirst(cleaned, EN_TASK_PATTERNS);
	if (enTask) {
		return { kind: 'task', title: capitalise(enTask), lang: 'en' };
	}

	const ruRoutine = matchFirst(cleaned, RU_ROUTINE_PATTERNS);
	if (ruRoutine) {
		return {
			kind: 'routine',
			title: capitalise(ruRoutine),
			raw: ruRoutine,
			lang: 'ru',
		};
	}
	const enRoutine = matchFirst(cleaned, EN_ROUTINE_PATTERNS);
	if (enRoutine) {
		return {
			kind: 'routine',
			title: capitalise(enRoutine),
			raw: enRoutine,
			lang: 'en',
		};
	}

	const promise = parsePromiseUtterance(cleaned, now);
	if (promise) {
		return { kind: 'routine', title: promise.title, raw: cleaned, lang };
	}

	const ruNote = matchFirst(cleaned, RU_NOTE_PATTERNS);
	if (ruNote) {
		return {
			kind: 'note',
			pageQuery: resolvedDefaultPage,
			text: ruNote,
			lang: 'ru',
		};
	}
	const enNote = matchFirst(cleaned, EN_NOTE_PATTERNS);
	if (enNote) {
		return {
			kind: 'note',
			pageQuery: resolvedDefaultPage,
			text: enNote,
			lang: 'en',
		};
	}

	return {
		kind: 'note',
		pageQuery: resolvedDefaultPage,
		text: cleaned,
		lang,
	};
};

const normalizeForMatch = (value: string): string =>
	value
		.toLowerCase()
		.replace(/ё/g, 'е')
		.replace(/[^\p{L}\p{N}\s]+/gu, ' ')
		.replace(/\s+/g, ' ')
		.trim();

const levenshtein = (a: string, b: string): number => {
	if (a === b) return 0;
	if (!a.length) return b.length;
	if (!b.length) return a.length;
	let prev = Array.from({ length: b.length + 1 }, (_, i) => i);
	for (let i = 1; i <= a.length; i++) {
		const curr = [i];
		for (let j = 1; j <= b.length; j++) {
			const cost = a[i - 1] === b[j - 1] ? 0 : 1;
			curr[j] = Math.min(prev[j] + 1, curr[j - 1] + 1, prev[j - 1] + cost);
		}
		prev = curr;
	}
	return prev[b.length];
};

const similarity = (a: string, b: string): number => {
	const maxLen = Math.max(a.length, b.length);
	if (maxLen === 0) return 1;
	return 1 - levenshtein(a, b) / maxLen;
};

export const matchPageByTitle = <T extends PageLike>(
	pages: T[],
	query: string,
): T | null => {
	const needle = normalizeForMatch(query);
	if (!needle) return null;

	const active = pages.filter((p) => !p.deleted_at);
	if (!active.length) return null;

	const scored: Array<{ page: T; tier: number; score: number; len: number }> =
		[];

	for (const page of active) {
		const title = normalizeForMatch(page.title);
		if (!title) continue;
		if (title === needle) {
			scored.push({ page, tier: 4, score: 1, len: title.length });
		} else if (title.startsWith(needle)) {
			scored.push({
				page,
				tier: 3,
				score: needle.length / title.length,
				len: title.length,
			});
		} else if (title.includes(needle)) {
			scored.push({
				page,
				tier: 2,
				score: needle.length / title.length,
				len: title.length,
			});
		} else if (title.length >= 3 && needle.includes(title)) {
			scored.push({
				page,
				tier: 1,
				score: title.length / needle.length,
				len: title.length,
			});
		} else {
			const sim = similarity(needle, title);
			if (sim >= MIN_FUZZY_SCORE) {
				scored.push({ page, tier: 0, score: sim, len: title.length });
			}
		}
	}

	if (!scored.length) return null;
	scored.sort((a, b) => {
		if (b.tier !== a.tier) return b.tier - a.tier;
		if (b.score !== a.score) return b.score - a.score;
		return a.len - b.len;
	});
	return scored[0].page;
};

const pad = (n: number): string => String(n).padStart(2, '0');

export const formatTimestampedBullet = (
	text: string,
	now: Date = new Date(),
): string => {
	const stamp = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`;
	return `- [${stamp}] ${cleanSpaces(text)}`;
};

const truncateTitle = (title: string): string => {
	const trimmed = cleanSpaces(title);
	if (trimmed.length <= SHORT_TITLE_LIMIT) return trimmed;
	return `${trimmed.slice(0, SHORT_TITLE_LIMIT - 1).trimEnd()}…`;
};

const resolveActiveWorkspaceId = async (): Promise<number | undefined> => {
	const [{ default: store }, { getWorkspaces }] = await Promise.all([
		import('@/store'),
		import('@/actions/tmgr/workspaces'),
	]);
	const fromGetter = store.getters?.currentWorkspaceId as
		number | null | undefined;
	if (typeof fromGetter === 'number' && fromGetter > 0) return fromGetter;
	const workspaces = await getWorkspaces();
	const def = workspaces.find((ws) => ws.is_default) ?? workspaces[0];
	return def?.id;
};

const defaultDeps: VoiceActionDeps = {
	now: () => new Date(),
	getWorkspaceId: resolveActiveWorkspaceId,
	getStatuses: async (workspaceId) => {
		const { getStatusesOfWorkspace } = await import('@/actions/tmgr/statuses');
		return getStatusesOfWorkspace(workspaceId);
	},
	createTask: async (task) => {
		const { createTask } = await import('@/actions/tmgr/tasks');
		return createTask(task);
	},
	createDailyTask: async (task) => {
		const { createDailyTask } = await import('@/actions/tmgr/daily-tasks');
		return createDailyTask(task);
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
	getPages: async () => {
		const { getPagesTree } = await import('@/actions/tmgr/pages');
		return getPagesTree(false);
	},
	appendToPage: async (id, payload) => {
		const { appendToPage } = await import('@/actions/tmgr/pages');
		return appendToPage(id, payload);
	},
	createPage: async (payload) => {
		const { createPage } = await import('@/actions/tmgr/pages');
		return createPage(payload);
	},
};

export const executeVoiceAction = async (
	transcript: string,
	defaultPage = DEFAULT_NOTES_PAGE,
	overrides?: Partial<VoiceActionDeps>,
): Promise<VoiceActionExecutionResult> => {
	const deps: VoiceActionDeps = { ...defaultDeps, ...overrides };
	const now = deps.now();
	const action = parseVoiceAction(transcript, defaultPage, now);
	if (!action) {
		return { ok: false, message: 'Nothing to execute' };
	}

	const ru = action.lang === 'ru';
	try {
		const workspaceId = await deps.getWorkspaceId();
		switch (action.kind) {
			case 'task': {
				const statuses = workspaceId
					? await deps.getStatuses(workspaceId).catch(() => [] as Status[])
					: [];
				await deps.createTask({
					title: action.title,
					status: 'created',
					status_id: pickDefaultStatusId(statuses),
					workspace_id: workspaceId,
					is_daily_routine: false,
				} as Task);
				const short = truncateTitle(action.title);
				return {
					ok: true,
					message: ru ? `Задача создана: ${short}` : `Task created: ${short}`,
				};
			}

			case 'routine': {
				const scheduled =
					parsePromiseUtterance(action.raw, now) ??
					parseRoutineSchedule(action.raw, now, action.lang);
				if (scheduled) {
					await deps.createScheduledRoutine({
						...buildVoiceRoutineBody(scheduled),
						...(workspaceId ? { workspace_id: workspaceId } : {}),
					});
				} else {
					await deps.createDailyTask({
						title: action.title,
						workspace_id: workspaceId,
					} as Task);
				}
				return {
					ok: true,
					message: ru ? 'Рутина создана' : 'Routine created',
				};
			}

			case 'page_append': {
				const pages = await deps.getPages();
				const matched = matchPageByTitle(pages, action.pageQuery);
				if (!matched) {
					return {
						ok: false,
						message: ru
							? `Страница «${action.pageQuery}» не найдена`
							: `Page "${action.pageQuery}" not found`,
					};
				}
				const bullet = formatTimestampedBullet(action.text, now);
				await deps.appendToPage(matched.id, {
					markdown: bullet,
					...(workspaceId ? { workspace_id: workspaceId } : {}),
				});
				return {
					ok: true,
					message: ru
						? `Записано в «${matched.title}»`
						: `Appended to "${matched.title}"`,
				};
			}

			case 'note': {
				const pages = await deps.getPages();
				const matched = matchPageByTitle(pages, action.pageQuery);
				const bullet = formatTimestampedBullet(action.text, now);
				if (matched) {
					await deps.appendToPage(matched.id, {
						markdown: bullet,
						...(workspaceId ? { workspace_id: workspaceId } : {}),
					});
					return {
						ok: true,
						message: ru
							? `Сохранено в ${matched.title}`
							: `Saved to ${matched.title}`,
					};
				}
				const created = await deps.createPage({
					title: action.pageQuery,
					type: 'plain',
					body: `${bullet}\n`,
				});
				const pageTitle = created?.title || action.pageQuery;
				return {
					ok: true,
					message: ru ? `Сохранено в ${pageTitle}` : `Saved to ${pageTitle}`,
				};
			}
		}
	} catch (error: any) {
		const detail =
			error?.response?.data?.message ||
			(error instanceof Error ? error.message : String(error || ''));
		return {
			ok: false,
			message:
				detail.trim() ||
				(ru ? 'Не удалось выполнить действие' : 'Voice action failed'),
		};
	}
};
