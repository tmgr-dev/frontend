import type { PageSearchHit, PageType } from '@/actions/tmgr/pages';
import type { Task } from '@/actions/tmgr/tasks';
import type { CardView } from '@/decisions/types';
import type {
	OverlayChatSession,
	OverlayRoomRef,
} from '@/recorder-overlay/api';

export const MAX_BRIEF_ITEMS_PER_GROUP = 5;
const MAX_KEYWORDS = 8;
const MAX_SNIPPET_LENGTH = 140;
const DEFAULT_SOURCE_TIMEOUT_MS = 15000;

export type BriefSourceKey = 'tasks' | 'pages' | 'decisions';

export interface BriefTaskItem {
	id: number;
	title: string;
	status: string;
	category: string | null;
	blocked: boolean;
	blockedReason: string | null;
	snippet: string;
	updatedAt: string | null;
	route: string | null;
	score: number;
}

export interface BriefPageItem {
	id: number;
	slug: string;
	title: string;
	type: PageType;
	snippet: string;
	updatedAt: string | null;
	route: string | null;
	score: number;
}

export type BriefPromiseKind = 'decision' | 'promise' | 'waiting';

export interface BriefPromiseItem {
	id: string;
	kind: BriefPromiseKind;
	title: string;
	detail: string;
	status: string | null;
	updatedAt: string | null;
	route: string | null;
	score: number;
}

export interface PreMeetingBrief {
	topic: string;
	keywords: string[];
	tasks: BriefTaskItem[];
	pages: BriefPageItem[];
	promises: BriefPromiseItem[];
	warnings: BriefSourceKey[];
	generatedAt: number;
}

export interface BriefFetchDeps {
	fetchOpenTasks: (search?: string, signal?: AbortSignal) => Promise<Task[]>;
	searchPages: (
		query: string,
		limit: number,
		signal?: AbortSignal,
	) => Promise<PageSearchHit[]>;
	fetchDecisions: (signal?: AbortSignal) => Promise<CardView[]>;
}

export interface FetchPreMeetingBriefOptions {
	workspaceCode?: string | null;
	signal?: AbortSignal;
	timeoutMs?: number;
	deps?: Partial<BriefFetchDeps>;
}

export interface BriefMarkdownLabels {
	heading: string;
	tasks: string;
	pages: string;
	promises: string;
	empty: string;
	kindDecision: string;
	kindPromise: string;
	kindWaiting: string;
}

const DEFAULT_MARKDOWN_LABELS: BriefMarkdownLabels = {
	heading: 'Pre-Meeting Brief',
	tasks: 'Open Tasks',
	pages: 'Past Pages',
	promises: 'Promises & Waiting',
	empty: 'No matching tasks, pages, or promises found.',
	kindDecision: 'Decision',
	kindPromise: 'Promise',
	kindWaiting: 'Waiting',
};

const STOP_WORDS = new Set([
	// English
	'the',
	'and',
	'for',
	'with',
	'from',
	'this',
	'that',
	'into',
	'about',
	'over',
	'under',
	'our',
	'your',
	'their',
	'call',
	'meeting',
	'sync',
	'chat',
	'talk',
	'update',
	'weekly',
	'daily',
	'standup',
	'on',
	'in',
	'to',
	'of',
	'at',
	'by',
	'as',
	'is',
	'are',
	'was',
	'be',
	'or',
	'an',
	're',
	'fw',
	// Russian
	'и',
	'в',
	'во',
	'на',
	'по',
	'с',
	'со',
	'к',
	'ко',
	'о',
	'об',
	'от',
	'до',
	'за',
	'из',
	'у',
	'про',
	'для',
	'при',
	'без',
	'над',
	'под',
	'или',
	'но',
	'а',
	'не',
	'ни',
	'да',
	'как',
	'что',
	'это',
	'все',
	'всё',
	'мы',
	'вы',
	'он',
	'она',
	'они',
	'его',
	'её',
	'их',
	'наш',
	'ваш',
	'созвон',
	'встреча',
	'синк',
	'звонок',
	'митинг',
	'обсуждение',
]);

const CLOSED_STATUS_NAMES = new Set([
	'done',
	'completed',
	'closed',
	'archived',
	'выполнено',
	'готово',
	'закрыто',
	'архив',
]);

const PROMISE_RE = /\bpromises?\b|обещан|обещал/iu;
const WAITING_RE = /\b(waiting|blocked)\b|ожидан|жд[её]м|заблокир/iu;
const CYRILLIC_INFLECTION_RE = /^[\u0400-\u04ff]{3,}[аяуюеиыойь]$/u;

const collapseWhitespace = (text: string | null | undefined): string =>
	(text ?? '').replace(/\s+/g, ' ').trim();

const stripHtml = (text: string | null | undefined): string =>
	collapseWhitespace((text ?? '').replace(/<[^>]+>/g, ' '));

const truncate = (text: string, max = MAX_SNIPPET_LENGTH): string => {
	const clean = collapseWhitespace(text);
	if (clean.length <= max) return clean;
	return `${clean.slice(0, Math.max(1, max - 1)).trimEnd()}…`;
};

const toTimestamp = (value: string | number | null | undefined): number => {
	if (typeof value === 'number' && Number.isFinite(value)) return value;
	if (typeof value === 'string' && value.trim()) {
		const parsed = Date.parse(value);
		if (!Number.isNaN(parsed)) return parsed;
	}
	return 0;
};

const toIso = (ms: number | null | undefined): string | null => {
	if (typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) return null;
	try {
		return new Date(ms).toISOString();
	} catch {
		return null;
	}
};

export const extractBriefKeywords = (topic: string): string[] => {
	const tokens = (topic ?? '').toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
	const dedup = (list: string[]) => {
		const seen = new Set<string>();
		const out: string[] = [];
		for (const token of list) {
			if (!seen.has(token)) {
				seen.add(token);
				out.push(token);
			}
		}
		return out;
	};

	const longTokens = dedup(tokens.filter((token) => token.length >= 2));
	const filtered = longTokens.filter((token) => !STOP_WORDS.has(token));
	if (filtered.length) return filtered.slice(0, MAX_KEYWORDS);
	if (longTokens.length) return longTokens.slice(0, MAX_KEYWORDS);
	return dedup(tokens).slice(0, MAX_KEYWORDS);
};

const stemVariant = (keyword: string): string | null => {
	if (CYRILLIC_INFLECTION_RE.test(keyword)) {
		return keyword.slice(0, -1);
	}
	return null;
};

const escapeRegExp = (value: string): string =>
	value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const hasWordPrefix = (text: string, prefix: string): boolean => {
	if (!text || !prefix) return false;
	const re = new RegExp(`(^|[^\\p{L}\\p{N}])${escapeRegExp(prefix)}`, 'u');
	return re.test(text);
};

export const scoreBriefMatch = (
	primary: string,
	secondary: string,
	phrase: string,
	keywords: string[],
): number => {
	const primaryLower = primary.toLowerCase();
	const secondaryLower = secondary.toLowerCase();
	const phraseLower = collapseWhitespace(phrase).toLowerCase();

	let score = 0;
	if (phraseLower.length >= 2) {
		if (primaryLower.includes(phraseLower)) score += 10;
		else if (secondaryLower.includes(phraseLower)) score += 5;
	}

	let matchedKeywords = 0;
	for (const keyword of keywords) {
		let matched = false;
		if (primaryLower.includes(keyword)) {
			score += 4;
			matched = true;
		} else if (secondaryLower.includes(keyword)) {
			score += 2;
			matched = true;
		} else {
			const stem = stemVariant(keyword);
			if (stem) {
				if (hasWordPrefix(primaryLower, stem)) {
					score += 2;
					matched = true;
				} else if (hasWordPrefix(secondaryLower, stem)) {
					score += 1;
					matched = true;
				}
			}
		}
		if (matched) matchedKeywords += 1;
	}

	if (keywords.length > 1 && matchedKeywords === keywords.length) {
		score += 3;
	}
	return score;
};

const extractCategoryTitle = (task: Task): string | null => {
	if (
		task.category &&
		typeof task.category === 'object' &&
		typeof task.category.title === 'string'
	) {
		return task.category.title.trim() || null;
	}
	return null;
};

const isOpenTask = (task: Task): boolean => {
	if (task.deleted_at) return false;
	const status = (task.status ?? '').trim().toLowerCase();
	return !CLOSED_STATUS_NAMES.has(status);
};

const classifyPromiseOrWaitingTask = (
	task: Task,
): 'promise' | 'waiting' | null => {
	const category = extractCategoryTitle(task) ?? '';
	const status = task.status ?? '';
	const title = task.title ?? '';
	const combined = `${category} ${status} ${title}`;
	if (PROMISE_RE.test(combined)) return 'promise';
	if (task.blocked || Boolean(task.blocked_reason?.trim())) return 'waiting';
	if (WAITING_RE.test(combined)) return 'waiting';
	return null;
};

const isTauriRuntime = (): boolean =>
	typeof window !== 'undefined' &&
	Boolean(
		(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ ||
		(window as unknown as Record<string, unknown>).__TAURI__,
	);

const defaultFetchOpenTasks = async (search?: string): Promise<Task[]> => {
	const { getTasks } = await import('@/actions/tmgr/tasks');
	const response = await getTasks(
		{
			page: 1,
			per_page: search ? 25 : 100,
			params: search ? { search } : {},
		},
		true,
	);
	return Array.isArray(response?.data) ? response.data : [];
};

const defaultSearchPages = async (
	query: string,
	limit: number,
): Promise<PageSearchHit[]> => {
	const { searchPages } = await import('@/actions/tmgr/pages');
	const hits = await searchPages(query, { limit });
	return Array.isArray(hits) ? hits : [];
};

const defaultFetchDecisions = async (): Promise<CardView[]> => {
	if (!isTauriRuntime()) return [];
	const core = await import('@tauri-apps/api/core');
	const cards = await core.invoke<CardView[]>('decisions_list');
	return Array.isArray(cards) ? cards : [];
};

const taskRoute = (
	workspaceCode: string | null | undefined,
	taskId: number,
): string | null =>
	workspaceCode ? `/${workspaceCode}/tasks/${taskId}` : null;

const pageRoute = (
	workspaceCode: string | null | undefined,
	slug: string,
): string | null =>
	workspaceCode ? `/${workspaceCode}/pages/${encodeURIComponent(slug)}` : null;

const createAbortError = (): Error => {
	const err = new Error('Pre-meeting brief request aborted');
	err.name = 'AbortError';
	return err;
};

const raceAbortAndTimeout = <T>(
	promise: Promise<T>,
	signal?: AbortSignal,
	timeoutMs = DEFAULT_SOURCE_TIMEOUT_MS,
): Promise<T> => {
	if (signal?.aborted) {
		return Promise.reject(createAbortError());
	}
	return new Promise<T>((resolve, reject) => {
		let settled = false;
		const cleanup = () => {
			if (timer !== null) {
				clearTimeout(timer);
				timer = null;
			}
			signal?.removeEventListener('abort', onAbort);
		};
		const finishResolve = (value: T) => {
			if (settled) return;
			settled = true;
			cleanup();
			resolve(value);
		};
		const finishReject = (reason: unknown) => {
			if (settled) return;
			settled = true;
			cleanup();
			reject(reason);
		};
		const onAbort = () => finishReject(createAbortError());
		let timer: ReturnType<typeof setTimeout> | null =
			timeoutMs > 0
				? setTimeout(
						() => finishReject(new Error('Pre-meeting brief source timed out')),
						timeoutMs,
					)
				: null;
		signal?.addEventListener('abort', onAbort, { once: true });
		promise.then(finishResolve, finishReject);
	});
};

export const fetchPreMeetingBrief = async (
	topic: string,
	options: FetchPreMeetingBriefOptions = {},
): Promise<PreMeetingBrief> => {
	const cleanedTopic = collapseWhitespace(topic);
	const keywords = extractBriefKeywords(cleanedTopic);
	const generatedAt = Date.now();

	if (!cleanedTopic || !keywords.length) {
		return {
			topic: cleanedTopic,
			keywords,
			tasks: [],
			pages: [],
			promises: [],
			warnings: [],
			generatedAt,
		};
	}

	if (options.signal?.aborted) {
		throw createAbortError();
	}

	const deps: BriefFetchDeps = {
		fetchOpenTasks: options.deps?.fetchOpenTasks ?? defaultFetchOpenTasks,
		searchPages: options.deps?.searchPages ?? defaultSearchPages,
		fetchDecisions: options.deps?.fetchDecisions ?? defaultFetchDecisions,
	};
	const timeoutMs = options.timeoutMs ?? DEFAULT_SOURCE_TIMEOUT_MS;
	const decisionsActive =
		Boolean(options.deps?.fetchDecisions) || isTauriRuntime();

	const pageQueries = Array.from(
		new Set([cleanedTopic, ...keywords.slice(0, 2)]),
	);

	const taskFetches: Promise<Task[]>[] = [
		raceAbortAndTimeout(
			deps.fetchOpenTasks(undefined, options.signal),
			options.signal,
			timeoutMs,
		),
	];
	if (keywords[0]) {
		taskFetches.push(
			raceAbortAndTimeout(
				deps.fetchOpenTasks(keywords[0], options.signal),
				options.signal,
				timeoutMs,
			),
		);
	}

	const [taskResults, pageResults, decisionsResult] = await raceAbortAndTimeout(
		Promise.all([
			Promise.allSettled(taskFetches),
			Promise.allSettled(
				pageQueries.map((query) =>
					raceAbortAndTimeout(
						deps.searchPages(query, 15, options.signal),
						options.signal,
						timeoutMs,
					),
				),
			),
			Promise.allSettled([
				raceAbortAndTimeout(
					deps.fetchDecisions(options.signal),
					options.signal,
					timeoutMs,
				),
			]),
		]),
		options.signal,
		0,
	);

	if (options.signal?.aborted) {
		throw createAbortError();
	}

	const warnings: BriefSourceKey[] = [];

	// 1. Open tasks (and promise/waiting tasks)
	const taskMap = new Map<number, Task>();
	let anyTaskSucceeded = false;
	let anyTaskFailed = false;
	for (const result of taskResults) {
		if (result.status === 'fulfilled') {
			anyTaskSucceeded = true;
			for (const task of result.value) {
				if (typeof task?.id === 'number' && !taskMap.has(task.id)) {
					taskMap.set(task.id, task);
				}
			}
		} else {
			anyTaskFailed = true;
		}
	}
	if (anyTaskFailed) {
		warnings.push('tasks');
	}

	const matchedTasks: BriefTaskItem[] = [];
	const matchedPromises: BriefPromiseItem[] = [];

	for (const task of taskMap.values()) {
		if (!isOpenTask(task) || typeof task.id !== 'number') continue;
		const category = extractCategoryTitle(task);
		const description = stripHtml(task.description);
		const people = (task.mentioned_people ?? [])
			.map((person) => person.title)
			.join(' ');
		const secondary = [
			description,
			category ?? '',
			task.status ?? '',
			task.blocked_reason ?? '',
			people,
			task.user?.name ?? '',
		].join(' ');
		const score = scoreBriefMatch(
			task.title ?? '',
			secondary,
			cleanedTopic,
			keywords,
		);
		if (score <= 0) continue;

		const promiseKind = classifyPromiseOrWaitingTask(task);
		const route = taskRoute(options.workspaceCode, task.id);
		if (promiseKind) {
			const detail = truncate(
				task.blocked_reason || description || category || task.status || '',
			);
			matchedPromises.push({
				id: `task-${task.id}`,
				kind: promiseKind,
				title: collapseWhitespace(task.title),
				detail,
				status: task.status || null,
				updatedAt: task.updated_at ?? task.created_at ?? null,
				route,
				score,
			});
		} else {
			matchedTasks.push({
				id: task.id,
				title: collapseWhitespace(task.title),
				status: task.status ?? '',
				category,
				blocked: Boolean(task.blocked),
				blockedReason: task.blocked_reason ?? null,
				snippet: truncate(description),
				updatedAt: task.updated_at ?? task.created_at ?? null,
				route,
				score,
			});
		}
	}

	// 2. Past pages
	const pageMap = new Map<number, PageSearchHit>();
	let anyPageSucceeded = false;
	let anyPageFailed = false;
	for (const result of pageResults) {
		if (result.status === 'fulfilled') {
			anyPageSucceeded = true;
			for (const hit of result.value) {
				if (typeof hit?.id === 'number' && !pageMap.has(hit.id)) {
					pageMap.set(hit.id, hit);
				}
			}
		} else {
			anyPageFailed = true;
		}
	}
	if (anyPageFailed) {
		warnings.push('pages');
	}

	const matchedPages: BriefPageItem[] = [];
	for (const hit of pageMap.values()) {
		const snippetText = stripHtml(hit.snippet);
		let score = scoreBriefMatch(
			hit.title ?? '',
			snippetText,
			cleanedTopic,
			keywords,
		);
		// Server search already matched this hit; keep a baseline score of 1
		// so server-side stem/full-text hits are never dropped silently.
		if (score <= 0) score = 1;
		if (hit.type === 'meeting') score += 1;

		matchedPages.push({
			id: hit.id,
			slug: hit.slug,
			title: collapseWhitespace(hit.title),
			type: hit.type,
			snippet: truncate(snippetText),
			updatedAt: hit.updated_at ?? null,
			route: pageRoute(options.workspaceCode, hit.slug),
			score,
		});
	}

	// 3. Open Decisions cards
	const decisionOutcome = decisionsResult[0];
	const decisionsSucceeded =
		decisionsActive && decisionOutcome.status === 'fulfilled';
	if (decisionOutcome.status === 'rejected') {
		warnings.push('decisions');
	} else {
		for (const card of decisionOutcome.value) {
			if (!card || card.withdrawn) continue;
			if (card.state !== 'open' && card.state !== 'deferred') continue;
			const factsText = (card.facts ?? []).map((fact) => fact.text).join(' ');
			const secondary = [
				card.context ?? '',
				card.question ?? '',
				card.source?.title ?? '',
				factsText,
			].join(' ');
			const score = scoreBriefMatch(
				card.title ?? '',
				secondary,
				cleanedTopic,
				keywords,
			);
			if (score <= 0) continue;

			const detail = truncate(
				card.question || card.context || card.source?.title || '',
			);
			matchedPromises.push({
				id: `decision-${card.id}`,
				kind: 'decision',
				title: collapseWhitespace(card.title),
				detail,
				status: card.state,
				updatedAt: toIso(card.updated_ms ?? card.created_ms),
				route: null,
				score,
			});
		}
	}

	if (!anyTaskSucceeded && !anyPageSucceeded && !decisionsSucceeded) {
		throw new Error('Could not load pre-meeting brief from any source');
	}

	const sortAndCap = <T extends { score: number; updatedAt: string | null }>(
		items: T[],
	): T[] =>
		items
			.sort(
				(a, b) =>
					b.score - a.score ||
					toTimestamp(b.updatedAt) - toTimestamp(a.updatedAt),
			)
			.slice(0, MAX_BRIEF_ITEMS_PER_GROUP);

	return {
		topic: cleanedTopic,
		keywords,
		tasks: sortAndCap(matchedTasks),
		pages: sortAndCap(matchedPages),
		promises: sortAndCap(matchedPromises),
		warnings,
		generatedAt,
	};
};

export const formatPreMeetingBriefMarkdown = (
	brief: PreMeetingBrief,
	customLabels: Partial<BriefMarkdownLabels> = {},
): string => {
	const labels = { ...DEFAULT_MARKDOWN_LABELS, ...customLabels };
	const lines: string[] = [
		`## ${labels.heading}${brief.topic ? `: ${brief.topic}` : ''}`,
	];

	const hasAny =
		brief.tasks.length > 0 ||
		brief.pages.length > 0 ||
		brief.promises.length > 0;

	if (!hasAny) {
		lines.push('', labels.empty);
		return lines.join('\n');
	}

	if (brief.tasks.length) {
		lines.push('', `### ${labels.tasks}`);
		for (const task of brief.tasks) {
			const meta = [task.category, task.status].filter(Boolean).join(' · ');
			const suffix = meta ? ` (${meta})` : '';
			lines.push(`- ${task.title}${suffix}`);
		}
	}

	if (brief.pages.length) {
		lines.push('', `### ${labels.pages}`);
		for (const page of brief.pages) {
			const detail = page.snippet ? ` — ${page.snippet}` : '';
			lines.push(`- [${page.type}] ${page.title}${detail}`);
		}
	}

	if (brief.promises.length) {
		lines.push('', `### ${labels.promises}`);
		const kindLabel: Record<BriefPromiseKind, string> = {
			decision: labels.kindDecision,
			promise: labels.kindPromise,
			waiting: labels.kindWaiting,
		};
		for (const item of brief.promises) {
			const detail = item.detail ? ` — ${item.detail}` : '';
			lines.push(`- [${kindLabel[item.kind]}] ${item.title}${detail}`);
		}
	}

	return lines.join('\n');
};

export const selectManagerChatSession = (
	sessions: OverlayChatSession[],
): OverlayChatSession | null => {
	const managerSessions = sessions.filter((session) => session.isManager);
	if (!managerSessions.length) return null;
	return [...managerSessions].sort((a, b) => b.lastTsMs - a.lastTsMs)[0];
};

export const listManagerChatSessions = async (): Promise<
	OverlayChatSession[]
> => {
	if (!isTauriRuntime()) return [];
	const core = await import('@tauri-apps/api/core');
	const sessions = await core.invoke<OverlayChatSession[]>(
		'recorder_overlay_list_sessions',
	);
	return Array.isArray(sessions) ? sessions : [];
};

export const sendBriefToManagerChat = async (
	room: OverlayRoomRef,
	bodyMd: string,
): Promise<void> => {
	const core = await import('@tauri-apps/api/core');
	await core.invoke<void>('recorder_overlay_send_to_chat', { room, bodyMd });
};
