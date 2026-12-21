import { isDesktopApp } from '@/utils/desktop';
import { reactive } from 'vue';
import { decisionsGet, decisionsList } from '../decisions/api';
import type { CardView } from '../decisions/types';
import {
	extractDecisionCardIds,
	extractDecisionCardPrefixes,
	isDecisionCardId,
	isDecisionCardPrefix,
} from './format';

export const DEFAULT_NEGATIVE_TTL_MS = 60_000;
export const DEFAULT_INDEX_REFRESH_COOLDOWN_MS = 5_000;
export const DEFAULT_MAX_ENTRIES = 500;
export const DEFAULT_CONCURRENCY = 4;

interface CacheMeta {
	title: string | null;
	status?: string;
	expiresAt: number;
}

export type DecisionCardSummary = Pick<CardView, 'title' | 'state'>;
export type DecisionCardIndexEntry = Pick<CardView, 'id' | 'title' | 'state'>;

export interface DecisionCardTitleResolverOptions {
	fetchCard?: (
		id: string,
	) => Promise<Partial<DecisionCardSummary> | null | undefined>;
	listCards?: () => Promise<DecisionCardIndexEntry[] | null | undefined>;
	isAvailable?: () => boolean;
	negativeTtlMs?: number;
	indexRefreshCooldownMs?: number;
	maxEntries?: number;
	concurrency?: number;
	now?: () => number;
}

export interface DecisionCardTitleResolver {
	getTitle: (cardId: string) => string | undefined;
	peekTitle: (cardId: string) => string | undefined;
	resolvePrefix: (prefix: string) => string | undefined;
	prefetch: (cardIds: Iterable<string>) => void;
	prefetchPrefixes: (prefixes: Iterable<string>) => void;
	refreshIndex: () => void;
	clear: () => void;
}

const normalizeTitle = (value: unknown): string =>
	typeof value === 'string' ? value.replace(/\s+/g, ' ').trim() : '';

export const createDecisionCardTitleResolver = (
	options: DecisionCardTitleResolverOptions = {},
): DecisionCardTitleResolver => {
	const fetchCard = options.fetchCard ?? ((id: string) => decisionsGet(id));
	const listCards = options.listCards ?? (() => decisionsList());
	const isAvailable = options.isAvailable ?? isDesktopApp;
	const negativeTtlMs = options.negativeTtlMs ?? DEFAULT_NEGATIVE_TTL_MS;
	const indexRefreshCooldownMs =
		options.indexRefreshCooldownMs ?? DEFAULT_INDEX_REFRESH_COOLDOWN_MS;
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
	let indexInFlight = false;
	let indexRefreshPending = false;
	let indexLoaded = false;
	let indexNextAllowedAt = 0;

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

	const loadIndex = (force: boolean): void => {
		if (!isAvailable()) return;
		if (indexInFlight) {
			if (force) indexRefreshPending = true;
			return;
		}
		if (!force && indexLoaded && now() < indexNextAllowedAt) return;
		indexInFlight = true;
		indexRefreshPending = false;
		const gen = generation;
		let request: Promise<DecisionCardIndexEntry[] | null | undefined>;
		try {
			request = Promise.resolve(listCards());
		} catch (err) {
			request = Promise.reject(err);
		}
		void request
			.then(
				(cards) => {
					if (gen !== generation) return;
					indexLoaded = true;
					indexNextAllowedAt = now() + indexRefreshCooldownMs;
					if (!Array.isArray(cards)) return;
					for (const card of cards) {
						if (!card || !isDecisionCardId(card.id)) continue;
						const normalized = normalizeTitle(card.title);
						if (normalized) {
							setCache(card.id, {
								title: normalized,
								status: card.state,
								expiresAt: Number.POSITIVE_INFINITY,
							});
						}
					}
				},
				() => {
					if (gen !== generation) return;
					indexNextAllowedAt = now() + negativeTtlMs;
				},
			)
			.finally(() => {
				indexInFlight = false;
				if (gen === generation && indexRefreshPending) {
					loadIndex(true);
				}
			});
	};

	const resolvePrefix = (prefix: string): string | undefined => {
		if (!isDecisionCardPrefix(prefix)) return undefined;
		let match: string | undefined;
		for (const id of Object.keys(titles)) {
			const title = titles[id];
			if (typeof title !== 'string' || title.length === 0) continue;
			if (!id.startsWith(prefix)) continue;
			if (match !== undefined) return undefined;
			match = id;
		}
		return match;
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
		resolvePrefix,
		prefetch(cardIds: Iterable<string>): void {
			for (const id of cardIds) schedule(id);
		},
		prefetchPrefixes(prefixes: Iterable<string>): void {
			let hasValid = false;
			let hasUnresolved = false;
			for (const prefix of prefixes) {
				if (!isDecisionCardPrefix(prefix)) continue;
				hasValid = true;
				if (!resolvePrefix(prefix)) hasUnresolved = true;
			}
			if (!hasValid) return;
			if (!indexLoaded || hasUnresolved) loadIndex(false);
		},
		refreshIndex(): void {
			loadIndex(true);
		},
		clear(): void {
			generation += 1;
			indexLoaded = false;
			indexRefreshPending = false;
			indexNextAllowedAt = 0;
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

export const resolveDecisionCardPrefix = (prefix: string): string | undefined =>
	decisionCardTitles.resolvePrefix(prefix);

export const refreshDecisionCardIndex = (): void =>
	decisionCardTitles.refreshIndex();

export const prefetchDecisionCardTitlesFromHtml = (
	html: string | undefined,
): void => {
	if (!html) return;
	const ids = extractDecisionCardIds(html);
	if (ids.length > 0) decisionCardTitles.prefetch(ids);
	const prefixes = extractDecisionCardPrefixes(html);
	if (prefixes.length > 0) decisionCardTitles.prefetchPrefixes(prefixes);
};
