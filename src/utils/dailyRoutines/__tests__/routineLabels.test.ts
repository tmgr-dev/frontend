import type { RoutineLabel } from '@/types/dailyRoutine';
import {
	NEUTRAL_COLOR,
	NO_LABEL,
	effectiveLabels,
	filterByLabels,
	groupByLabel,
	labelDots,
	normalizeLabelFilter,
	primaryColor,
	routineCountForLabel,
} from '../categoryMap';

const label = (id: number, over: Partial<RoutineLabel> = {}): RoutineLabel => ({
	id,
	name: `L${id}`,
	color: `#00000${id}`,
	builtin_key: null,
	...over,
});

const work = label(1, { name: 'Work', color: '#5b8cff', builtin_key: 'work' });
const gym = label(2, { name: 'Gym', color: '#22c55e' });
const user = [work, gym, label(3), label(4), label(5)];

const entry = (task_id: number, over: Record<string, unknown> = {}) => ({
	task_id,
	routine_labels: [] as RoutineLabel[],
	routine_category: { id: 'none', name: 'General', color: '#888888' },
	...over,
});

describe('effectiveLabels', () => {
	it('returns the labels of the routine in order', () => {
		const e = entry(1, { routine_labels: [gym, work] });
		expect(effectiveLabels(e, user).map((l) => l.id)).toEqual([2, 1]);
	});

	it('reflects a rename or recolor from the user list', () => {
		const e = entry(1, {
			routine_labels: [{ ...gym, name: 'Old', color: '#111111' }],
		});
		expect(effectiveLabels(e, user)[0]).toMatchObject({
			name: 'Gym',
			color: '#22c55e',
		});
	});

	it('falls back to the built-in label with that key when labels are empty', () => {
		const e = entry(1, {
			routine_category: { id: 'work', name: 'Work', color: '#5b8cff' },
		});
		expect(effectiveLabels(e, user)).toEqual([work]);
		expect(effectiveLabels({ routine_category: 'work' }, user)).toEqual([work]);
	});

	it('falls back to the static category when the user has no such label', () => {
		const [l] = effectiveLabels({ routine_category: 'health' }, []);
		expect(l).toMatchObject({ name: 'Health', color: '#22c55e', id: 0 });
	});

	it('has no labels for General', () => {
		expect(effectiveLabels(entry(1), user)).toEqual([]);
		expect(effectiveLabels({ routine_category: 'none' }, user)).toEqual([]);
	});
});

describe('primaryColor and dots', () => {
	it('uses the first label color and neutral without labels', () => {
		expect(primaryColor(entry(1, { routine_labels: [gym, work] }), user)).toBe(
			'#22c55e',
		);
		expect(primaryColor(entry(1), user)).toBe(NEUTRAL_COLOR);
	});

	it('shows no dots for a single label', () => {
		expect(labelDots([work])).toEqual({ dots: [], more: 0 });
		expect(labelDots([])).toEqual({ dots: [], more: 0 });
	});

	it('shows the other labels as dots, at most 3, then +N', () => {
		expect(labelDots([work, gym, user[2]])).toMatchObject({ more: 0 });
		expect(labelDots([work, gym, user[2]]).dots.map((l) => l.id)).toEqual([
			2, 3,
		]);
		const many = labelDots([work, gym, user[2], user[3], user[4]]);
		expect(many.dots.map((l) => l.id)).toEqual([2, 3, 4]);
		expect(many.more).toBe(1);
	});
});

describe('filterByLabels', () => {
	const a = entry(1, { routine_labels: [work] });
	const b = entry(2, { routine_labels: [gym, work] });
	const c = entry(3, { routine_labels: [gym] });
	const none = entry(4);
	const all = [a, b, c, none];

	it('returns everything with an empty selection', () => {
		expect(filterByLabels(all, [], user)).toEqual(all);
	});

	it('matches routines with ANY selected label', () => {
		expect(filterByLabels(all, [1], user).map((e) => e.task_id)).toEqual([
			1, 2,
		]);
		expect(filterByLabels(all, [1, 2], user).map((e) => e.task_id)).toEqual([
			1, 2, 3,
		]);
	});

	it('No label matches routines without labels, alone or combined', () => {
		expect(filterByLabels(all, [NO_LABEL], user).map((e) => e.task_id)).toEqual(
			[4],
		);
		expect(
			filterByLabels(all, [NO_LABEL, 2], user).map((e) => e.task_id),
		).toEqual([2, 3, 4]);
	});

	it('uses the compatibility fallback for old entries', () => {
		const old = entry(5, { routine_category: { id: 'work' } });
		expect(filterByLabels([old, none], [1], user)).toEqual([old]);
		expect(filterByLabels([old, none], [NO_LABEL], user)).toEqual([none]);
	});

	it('drops stale ids from a stored selection', () => {
		expect(normalizeLabelFilter([1, 99, NO_LABEL], user)).toEqual([
			1,
			NO_LABEL,
		]);
	});
});

describe('groupByLabel', () => {
	it('lists a routine under each of its labels and keeps No label last', () => {
		const a = entry(1, { routine_labels: [gym, work] });
		const b = entry(2, { routine_labels: [work] });
		const n = entry(3);
		const groups = groupByLabel([a, b, n], user);
		expect(
			groups.map((g) => [g.label?.id ?? null, g.entries.map((e) => e.task_id)]),
		).toEqual([
			[1, [1, 2]],
			[2, [1]],
			[null, [3]],
		]);
	});

	it('has no No label group when every routine has a label', () => {
		expect(
			groupByLabel([entry(1, { routine_labels: [work] })], user),
		).toHaveLength(1);
	});
});

describe('routineCountForLabel', () => {
	it('counts distinct routines carrying the label', () => {
		const entries = [
			entry(1, { routine_labels: [work] }),
			entry(1, { routine_labels: [work] }),
			entry(2, { routine_labels: [gym, work] }),
			entry(3, { routine_labels: [gym] }),
		];
		expect(routineCountForLabel(entries, 1, user)).toBe(2);
		expect(routineCountForLabel(entries, 2, user)).toBe(2);
		expect(routineCountForLabel(entries, 4, user)).toBe(0);
	});
});
