import { isFinal } from './answer';
import { DEFAULT_SORT, type QueueSort } from './sort';
import type { CardPriority, CardState, CardView } from './types';

export type PinnedSection = 'top' | 'bottom';

export interface QueueGroup {
	key: string;
	label: string;
	agent: string;
	cards: CardView[];
	pinned?: PinnedSection;
	flat?: boolean;
}

export interface QueueFilter {
	kinds: string[];
	priorities: string[];
	groups: string[];
}

export interface FilterOption {
	value: string;
	label: string;
	count: number;
}

export interface FilterOptions {
	kinds: FilterOption[];
	priorities: FilterOption[];
	groups: FilterOption[];
}

export interface QueueProgress {
	done: number;
	total: number;
	pending: number;
	percent: number;
}

const PENDING: CardState[] = ['open', 'deferred'];

export const isPending = (card: CardView): boolean =>
	PENDING.includes(card.state);

const baseName = (path: string): string => {
	const parts = path.split(/[\\/]/).filter(Boolean);
	return parts.length ? parts[parts.length - 1] : path;
};

export const groupKey = (card: CardView): string => {
	const { cwd, session, agent } = card.source;
	if (cwd) return `cwd:${cwd}`;
	if (session) return `session:${agent}:${session}`;
	return `agent:${agent}`;
};

export const groupLabel = (card: CardView): string => {
	const { cwd, title, agent } = card.source;
	if (cwd) return baseName(cwd);
	return title || agent;
};

export const WITHDRAWN_WINDOW_MS = 24 * 60 * 60 * 1000;

const PRIORITY_RANK: Record<CardPriority, number> = {
	urgent: 0,
	high: 1,
	medium: 2,
	low: 3,
};

export const priorityRank = (card: CardView): number =>
	PRIORITY_RANK[card.priority] ?? PRIORITY_RANK.medium;

export const isWithdrawn = (card: CardView): boolean =>
	card.state === 'closed' && card.withdrawn != null;

export const withdrawnCards = (
	cards: CardView[],
	now: number,
	query: string,
): CardView[] =>
	filterCards(
		cards.filter(
			(card) =>
				isWithdrawn(card) &&
				now - (card.withdrawn?.at_ms ?? 0) <= WITHDRAWN_WINDOW_MS,
		),
		query,
	).sort((a, b) => (b.withdrawn?.at_ms ?? 0) - (a.withdrawn?.at_ms ?? 0));

const rank = (card: CardView): number[] => [
	card.state === 'deferred' ? 1 : 0,
	priorityRank(card),
	card.blocking ? 0 : 1,
	card.created_ms,
];

export const compareCards = (a: CardView, b: CardView): number => {
	const ra = rank(a);
	const rb = rank(b);
	for (let i = 0; i < ra.length; i += 1) {
		if (ra[i] !== rb[i]) return ra[i] - rb[i];
	}
	return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
};

const sortValue = (card: CardView, sort: QueueSort): number | string => {
	switch (sort.key) {
		case 'priority':
			return priorityRank(card);
		case 'created':
			return card.created_ms;
		case 'updated':
			return card.updated_ms ?? card.created_ms;
		default:
			return card.title;
	}
};

export const compareBySort =
	(sort: QueueSort) =>
	(a: CardView, b: CardView): number => {
		if (sort.key === 'default') return compareCards(a, b);
		const va = sortValue(a, sort);
		const vb = sortValue(b, sort);
		const order =
			typeof va === 'string'
				? va.localeCompare(vb as string, undefined, {
						sensitivity: 'base',
						numeric: true,
					})
				: va - (vb as number);
		const sign = sort.dir === 'asc' ? 1 : -1;
		return order * sign || compareCards(a, b);
	};

export const visibleCards = (
	cards: CardView[],
	resolvedHere: ReadonlySet<string>,
): CardView[] =>
	cards.filter(
		(card) =>
			isPending(card) || (resolvedHere.has(card.id) && !isWithdrawn(card)),
	);

export const keepsDraft = (card: CardView, now: number): boolean =>
	isWithdrawn(card)
		? now - (card.withdrawn?.at_ms ?? 0) <= WITHDRAWN_WINDOW_MS
		: !isFinal(card);

const searchText = (card: CardView): string =>
	[
		card.title,
		card.context,
		card.question,
		...(card.links.items ?? [])
			.filter((item) => item.kind === 'task')
			.map((item) => item.label),
	]
		.filter(Boolean)
		.join('\n')
		.toLowerCase();

export const filterCards = (cards: CardView[], query: string): CardView[] => {
	const needle = query.trim().toLowerCase();
	if (!needle) return cards;
	return cards.filter((card) => searchText(card).includes(needle));
};

export const emptyFilter = (): QueueFilter => ({
	kinds: [],
	priorities: [],
	groups: [],
});

export const filterActive = (filter: QueueFilter): boolean =>
	filter.kinds.length + filter.priorities.length + filter.groups.length > 0;

export const applyFilter = (
	cards: CardView[],
	filter: QueueFilter,
): CardView[] =>
	filterActive(filter)
		? cards.filter(
				(card) =>
					(filter.kinds.length === 0 || filter.kinds.includes(card.kind)) &&
					(filter.priorities.length === 0 ||
						filter.priorities.includes(card.priority)) &&
					(filter.groups.length === 0 ||
						filter.groups.includes(groupKey(card))),
			)
		: cards;

const KIND_ORDER: string[] = [
	'decision',
	'review',
	'release',
	'check',
	'question',
	'permission',
	'stopped',
];

const PRIORITY_ORDER: string[] = ['urgent', 'high', 'medium', 'low'];

const tally = (
	cards: CardView[],
	selected: string[],
	valueOf: (card: CardView) => string,
	labelOf: (card: CardView) => string,
	labelFor: (value: string) => string,
): FilterOption[] => {
	const map = new Map<string, FilterOption>();
	for (const card of cards.filter(isPending)) {
		const value = valueOf(card);
		const option = map.get(value);
		if (option) option.count += 1;
		else map.set(value, { value, label: labelOf(card), count: 1 });
	}
	for (const value of selected) {
		if (!map.has(value))
			map.set(value, { value, label: labelFor(value), count: 0 });
	}
	return [...map.values()];
};

const byOrder = (order: string[]) => (a: FilterOption, b: FilterOption) =>
	(order.indexOf(a.value) + 1 || order.length + 1) -
	(order.indexOf(b.value) + 1 || order.length + 1);

export const filterOptions = (
	cards: CardView[],
	filter: QueueFilter,
	labels: { kind: (kind: string) => string; priority: (p: string) => string },
): FilterOptions => ({
	kinds: tally(
		cards,
		filter.kinds,
		(c) => c.kind,
		(c) => labels.kind(c.kind),
		labels.kind,
	).sort(byOrder(KIND_ORDER)),
	priorities: tally(
		cards,
		filter.priorities,
		(c) => c.priority,
		(c) => labels.priority(c.priority),
		labels.priority,
	).sort(byOrder(PRIORITY_ORDER)),
	groups: tally(
		cards,
		filter.groups,
		groupKey,
		groupLabel,
		(value) =>
			value
				.replace(/^[a-z]+:/, '')
				.split(/[\\/]/)
				.filter(Boolean)
				.pop() ?? value,
	).sort((a, b) => a.label.localeCompare(b.label)),
});

export const buildQueue = (
	cards: CardView[],
	sort: QueueSort = DEFAULT_SORT,
): QueueGroup[] => {
	const top: CardView[] = [];
	const bottom: CardView[] = [];
	const rest: CardView[] = [];
	for (const card of cards) {
		const rank = card.manual_rank;
		if (rank == null || !isPending(card)) rest.push(card);
		else (rank < 0 ? top : bottom).push(card);
	}
	const byRank = (a: CardView, b: CardView) =>
		(a.manual_rank ?? 0) - (b.manual_rank ?? 0);
	const pinned = (section: PinnedSection, list: CardView[]): QueueGroup[] =>
		list.length
			? [
					{
						key: `pin:${section}`,
						label: '',
						agent: '',
						cards: list.sort(byRank),
						pinned: section,
					},
				]
			: [];
	if (sort.key !== 'default') {
		const compare = compareBySort(sort);
		const flat = (key: string, list: CardView[]): QueueGroup[] =>
			list.length
				? [{ key, label: '', agent: '', cards: list.sort(compare), flat: true }]
				: [];
		return [
			...pinned('top', top),
			...flat('sorted:pending', rest.filter(isPending)),
			...pinned('bottom', bottom),
			...flat(
				'sorted:done',
				rest.filter((card) => !isPending(card)),
			),
		];
	}
	const groups = buildGroups(rest);
	const firstDone = groups.findIndex((g) => !g.cards.some(isPending));
	const split = firstDone < 0 ? groups.length : firstDone;
	return [
		...pinned('top', top),
		...groups.slice(0, split),
		...pinned('bottom', bottom),
		...groups.slice(split),
	];
};

const buildGroups = (cards: CardView[]): QueueGroup[] => {
	const map = new Map<string, QueueGroup>();
	for (const card of cards) {
		const key = groupKey(card);
		let group = map.get(key);
		if (!group) {
			group = {
				key,
				label: groupLabel(card),
				agent: card.source.agent,
				cards: [],
			};
			map.set(key, group);
		}
		group.cards.push(card);
	}
	const groups = [...map.values()];
	for (const group of groups) {
		group.cards.sort((a, b) => {
			const doneA = isPending(a) ? 0 : 1;
			const doneB = isPending(b) ? 0 : 1;
			return doneA - doneB || compareCards(a, b);
		});
	}
	groups.sort((a, b) => {
		const first = (g: QueueGroup) => g.cards.find(isPending) ?? g.cards[0];
		const ga = first(a);
		const gb = first(b);
		const donea = isPending(ga) ? 0 : 1;
		const doneb = isPending(gb) ? 0 : 1;
		return donea - doneb || compareCards(ga, gb);
	});
	return groups;
};

export const flattenQueue = (groups: QueueGroup[]): CardView[] =>
	groups.flatMap((group) => group.cards);

export const queueProgress = (cards: CardView[]): QueueProgress => {
	const total = cards.length;
	const pending = cards.filter(isPending).length;
	const done = total - pending;
	return {
		done,
		total,
		pending,
		percent: total === 0 ? 0 : Math.round((done / total) * 100),
	};
};

export const nextCardId = (
	order: CardView[],
	currentId: string | null,
): string | null => {
	const start = order.findIndex((card) => card.id === currentId);
	const rotated =
		start < 0 ? order : [...order.slice(start + 1), ...order.slice(0, start)];
	const candidates = rotated.filter(
		(card) => card.id !== currentId && isPending(card),
	);
	return (
		(candidates.find((card) => card.state === 'open') ?? candidates[0] ?? null)
			?.id ?? null
	);
};

export const selectionAfterFilter = (
	order: CardView[],
	query: string,
	filtering = false,
): string | null =>
	query.trim() || filtering ? (order[0]?.id ?? null) : initialCardId(order);

export const initialCardId = (order: CardView[]): string | null =>
	(order.find((card) => card.state === 'open') ?? order.find(isPending))?.id ??
	null;

export const stepCardId = (
	order: CardView[],
	currentId: string | null,
	delta: 1 | -1,
): string | null => {
	if (order.length === 0) return null;
	const at = order.findIndex((card) => card.id === currentId);
	if (at < 0) return order[0].id;
	return order[(at + delta + order.length) % order.length].id;
};
