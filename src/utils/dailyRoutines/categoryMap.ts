import type {
	RoutineCategory,
	RoutineCategoryId,
	RoutineLabel,
} from '@/types/dailyRoutine';

export const NEUTRAL_COLOR = '#888888';

export const ROUTINE_CATEGORIES: Record<RoutineCategoryId, RoutineCategory> = {
	work: { id: 'work', name: 'Work', color: '#5b8cff' },
	health: { id: 'health', name: 'Health', color: '#22c55e' },
	learn: { id: 'learn', name: 'Learn', color: '#a78bfa' },
	home: { id: 'home', name: 'Home', color: '#f5b54a' },
	social: { id: 'social', name: 'Social', color: '#ec4899' },
	none: { id: 'none', name: 'General', color: '#888888' },
};

export const ROUTINE_CATEGORY_LIST: RoutineCategory[] =
	Object.values(ROUTINE_CATEGORIES);

export function resolveCategory(id?: string | null): RoutineCategory {
	if (!id) return ROUTINE_CATEGORIES.none;
	return (
		(ROUTINE_CATEGORIES as Record<string, RoutineCategory>)[id] ??
		ROUTINE_CATEGORIES.none
	);
}

export function hexAlpha(hex: string, a: number): string {
	const h = hex.replace('#', '');
	const r = parseInt(h.slice(0, 2), 16);
	const g = parseInt(h.slice(2, 4), 16);
	const b = parseInt(h.slice(4, 6), 16);
	return `rgba(${r},${g},${b},${a})`;
}

export const LABEL_PALETTE = [
	'#5b8cff',
	'#22c55e',
	'#a78bfa',
	'#f5b54a',
	'#ec4899',
	'#14b8a6',
	'#f97316',
	'#ef4444',
	'#84cc16',
	'#06b6d4',
	'#6366f1',
	'#64748b',
];

export const MAX_LABELS_PER_ROUTINE = 10;
export const MAX_LABEL_DOTS = 3;
export const NO_LABEL = 'none';

export type LabelFilterKey = number | typeof NO_LABEL;

export interface LabelCarrier {
	routine_labels?: RoutineLabel[] | null;
	routine_category?: { id?: string } | string | null;
}

function categoryKeyOf(entry: LabelCarrier): string | null {
	const raw = entry.routine_category;
	const key = typeof raw === 'string' ? raw : raw?.id;
	return key && key !== 'none' ? key : null;
}

export function effectiveLabels(
	entry: LabelCarrier,
	userLabels: RoutineLabel[] = [],
): RoutineLabel[] {
	if (entry.routine_labels?.length) {
		const byId = new Map(userLabels.map((l) => [l.id, l]));
		return entry.routine_labels.map((l) => byId.get(l.id) ?? l);
	}
	const key = categoryKeyOf(entry);
	if (!key) return [];
	const own = userLabels.find((l) => l.builtin_key === key);
	if (own) return [own];
	const fallback = (ROUTINE_CATEGORIES as Record<string, RoutineCategory>)[key];
	return fallback
		? [
				{
					id: 0,
					name: fallback.name,
					color: fallback.color,
					builtin_key: key,
				},
			]
		: [];
}

export function primaryColor(
	entry: LabelCarrier,
	userLabels: RoutineLabel[] = [],
): string {
	return effectiveLabels(entry, userLabels)[0]?.color ?? NEUTRAL_COLOR;
}

export function labelDots(labels: RoutineLabel[]): {
	dots: RoutineLabel[];
	more: number;
} {
	const others = labels.slice(1);
	return {
		dots: others.slice(0, MAX_LABEL_DOTS),
		more: Math.max(0, others.length - MAX_LABEL_DOTS),
	};
}

export function normalizeLabelFilter(
	selected: LabelFilterKey[],
	userLabels: RoutineLabel[],
): LabelFilterKey[] {
	const ids = new Set(userLabels.map((l) => l.id));
	return selected.filter((k) => k === NO_LABEL || ids.has(k as number));
}

export function filterByLabels<T extends LabelCarrier>(
	entries: T[],
	selected: LabelFilterKey[],
	userLabels: RoutineLabel[] = [],
): T[] {
	if (!selected.length) return entries;
	const wantsNone = selected.includes(NO_LABEL);
	return entries.filter((e) => {
		const labels = effectiveLabels(e, userLabels);
		if (!labels.length) return wantsNone;
		return labels.some((l) => selected.includes(l.id));
	});
}

export interface LabelGroup<T> {
	key: string;
	label: RoutineLabel | null;
	entries: T[];
}

export function groupByLabel<T extends LabelCarrier>(
	entries: T[],
	userLabels: RoutineLabel[] = [],
): LabelGroup<T>[] {
	const groups = new Map<number, LabelGroup<T>>();
	const none: T[] = [];
	for (const e of entries) {
		const labels = effectiveLabels(e, userLabels);
		if (!labels.length) none.push(e);
		for (const l of labels) {
			const g = groups.get(l.id) ?? {
				key: `l${l.id}-${l.builtin_key ?? ''}`,
				label: l,
				entries: [],
			};
			g.entries.push(e);
			groups.set(l.id, g);
		}
	}
	const order = new Map(userLabels.map((l, i) => [l.id, i]));
	const out = [...groups.entries()]
		.sort(([a], [b]) => (order.get(a) ?? Infinity) - (order.get(b) ?? Infinity))
		.map(([, g]) => g);
	if (none.length) out.push({ key: 'none', label: null, entries: none });
	return out;
}

export function routineCountForLabel(
	entries: (LabelCarrier & { task_id: number })[],
	labelId: number,
	userLabels: RoutineLabel[] = [],
): number {
	const ids = new Set<number>();
	for (const e of entries) {
		if (effectiveLabels(e, userLabels).some((l) => l.id === labelId))
			ids.add(e.task_id);
	}
	return ids.size;
}
