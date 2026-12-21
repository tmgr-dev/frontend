import { isDesktopApp } from '@/utils/desktop';
import { reactive } from 'vue';
import { decisionsGet } from '../decisions/api';
import type { CardView } from '../decisions/types';
import { extractDecisionCardIds, isDecisionCardId } from './format';

export const DEFAULT_NEGATIVE_TTL_MS = 60_000;
export const DEFAULT_MAX_ENTRIES = 500;
export const DEFAULT_CONCURRENCY = 4;

interface CacheMeta {
	title: string | null;
	status?: string;
	expiresAt: number;
}

export type DecisionCardSummary = Pick<CardView, 'title' | 'state'>;

export interface DecisionCardTitleResolverOptions {
	fetchCard?: (
		id: string,
	) => Promise<Partial<DecisionCardSummary> | null | undefined>;
	isAvailable?: () => boolean;
	negativeTtlMs?: number;
	maxEntries?: number;
	concurrency?: number;
	now?: () => number;
}

export interface DecisionCardTitleResolver {
	getTitle: (cardId: string) => string | undefined;
	peekTitle: (cardId: string) => string | undefined;
	prefetch: (cardIds: Iterable<string>) => void;
	clear: () => void;
}

const normalizeTitle = (value: unknown): string =>
	typeof value === 'string' ? value.replace(/\s+/g, ' ').trim() : '';

export const createDecisionCardTitleResolver = (
	options: DecisionCardTitleResolverOptions = {},
): DecisionCardTitleResolver => {
	const fetchCard = options.fetchCard ?? ((id: string) => decisionsGet(id));
	const isAvailable = options.isAvailable ?? isDesktopApp;
	const negativeTtlMs = options.negativeTtlMs ?? DEFAULT_NEGATIVE_TTL_MS;
	const maxEntries = Math.max(1, options.maxEntries ?? DEFAULT_MAX_ENTRIES);
	const concurrency = Math.max(1, options.concurrency ?? DEFAULT_CONCURRENCY);
	const now = options.now ?? Date.now;

	const titles = reactive<Record<string, string | null>>({});
	const meta = new Map<string, CacheMeta>();
	const inFlight = new Set<string>();
	const queued = new Set<string>();
	const queue: string[] = [];
	let flushScheduled = false;
	let active = 0;
	let generation = 0;

	const isFresh = (entry: CacheMeta | undefined): boolean =>
		entry !== undefined && (entry.title !== null || now() < entry.expiresAt);

	const setCache = (id: string, entry: CacheMeta): void => {
		meta.delete(id);
		meta.set(id, entry);
		while (meta.size > maxEntries) {
			const oldest = meta.keys().next().value;
			if (oldest === undefined) break;
			meta.delete(oldest);
			delete titles[oldest];
		}
		if (entry.title !== null) {
			titles[id] = entry.title;
		} else if (typeof titles[id] === 'string') {
			delete titles[id];
		}
	};

	const drain = (): void => {
		flushScheduled = false;
		while (active < concurrency && queue.length > 0) {
			const id = queue.shift()!;
			queued.delete(id);
			if (inFlight.has(id) || isFresh(meta.get(id))) continue;
			inFlight.add(id);
			active += 1;
			const gen = generation;
			let request: Promise<Partial<DecisionCardSummary> | null | undefined>;
			try {
				request = Promise.resolve(fetchCard(id));
			} catch (err) {
				request = Promise.reject(err);
			}
			void request
				.then(
					(card) => {
						if (gen !== generation) return;
						const normalized = normalizeTitle(card?.title);
						if (normalized) {
							setCache(id, {
								title: normalized,
								status: card?.state,
								expiresAt: Number.POSITIVE_INFINITY,
							});
						} else {
							setCache(id, {
								title: null,
								status: card?.state,
								expiresAt: now() + negativeTtlMs,
							});
						}
					},
					() => {
						if (gen !== generation) return;
						setCache(id, {
							title: null,
							expiresAt: now() + negativeTtlMs,
						});
					},
				)
				.finally(() => {
					active -= 1;
					if (gen === generation) inFlight.delete(id);
					if (queue.length > 0) drain();
				});
		}
	};

	const schedule = (id: string): void => {
		if (!isDecisionCardId(id)) return;
		if (!isAvailable()) return;
		if (inFlight.has(id) || queued.has(id)) return;
		if (isFresh(meta.get(id))) return;
		queued.add(id);
		queue.push(id);
		if (!flushScheduled) {
			flushScheduled = true;
			queueMicrotask(drain);
		}
	};

	return {
		getTitle(cardId: string): string | undefined {
			if (!isDecisionCardId(cardId)) return undefined;
			const cached = titles[cardId];
			if (typeof cached === 'string' && cached.length > 0) return cached;
			schedule(cardId);
			return undefined;
		},
		peekTitle(cardId: string): string | undefined {
			if (!isDecisionCardId(cardId)) return undefined;
			const cached = titles[cardId];
			return typeof cached === 'string' && cached.length > 0
				? cached
				: undefined;
		},
		prefetch(cardIds: Iterable<string>): void {
			for (const id of cardIds) schedule(id);
		},
		clear(): void {
			generation += 1;
			meta.clear();
			inFlight.clear();
			queued.clear();
			queue.length = 0;
			for (const key of Object.keys(titles)) delete titles[key];
		},
	};
};

export const decisionCardTitles = createDecisionCardTitleResolver();

export const peekDecisionCardTitle = (cardId: string): string | undefined =>
	decisionCardTitles.peekTitle(cardId);

export const prefetchDecisionCardTitlesFromHtml = (
	html: string | undefined,
): void => {
	if (!html) return;
	const ids = extractDecisionCardIds(html);
	if (ids.length > 0) decisionCardTitles.prefetch(ids);
};
