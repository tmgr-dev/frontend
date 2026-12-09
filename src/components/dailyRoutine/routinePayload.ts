import type {
	RoutineEntry,
	RoutineFrequency,
	RoutineLabel,
} from '@/types/dailyRoutine';
import { effectiveLabels } from '@/utils/dailyRoutines/categoryMap';
import {
	isUnscheduledDraft,
	parseTimeStr,
} from '@/utils/dailyRoutines/routineDraft';

export interface RoutineDraft {
	id: number | null;
	title: string;
	description: string;
	labelIds: number[];
	timeH: number;
	timeM: number;
	durationMin: number;
	frequency: RoutineFrequency;
	interval: number | null;
	daysOfWeek: number[];
	dayOfMonth: number;
	month: number;
	reminderMin: number | null;
	reminderAlarm: boolean;
	unscheduled: boolean;
	scheduledDate: string;
}

export type RoutineScope = 'single' | 'following' | 'all';

const DOW_KEYS = ['MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT', 'SUN'];

function dowsToIndices(arr: any[] | null | undefined): number[] {
	if (!arr) return [];
	return arr
		.map((d: any) =>
			typeof d === 'number' ? d : DOW_KEYS.indexOf(String(d).toUpperCase()),
		)
		.filter((i: number) => i >= 0)
		.sort();
}

function parseIsoDate(iso: string): Date {
	const [y, m, d] = iso.split('-').map(Number);
	return new Date(y, m - 1, d);
}

/** Monday-based index (0 = MON) of an ISO date. */
function dowIndex(iso: string): number {
	return (parseIsoDate(iso).getDay() + 6) % 7;
}

/**
 * The Mon–Sun week that contains `iso` and the four weeks after it: one week
 * misses weekdays before a routine's start (or every other week of interval 2).
 */
export function occurrenceRangeOf(iso: string): { from: string; to: string } {
	const d = parseIsoDate(iso);
	const start = new Date(d);
	start.setDate(d.getDate() - dowIndex(iso));
	const end = new Date(start);
	end.setDate(start.getDate() + 34);
	const fmt = (x: Date) =>
		`${x.getFullYear()}-${String(x.getMonth() + 1).padStart(2, '0')}-${String(
			x.getDate(),
		).padStart(2, '0')}`;
	return { from: fmt(start), to: fmt(end) };
}

/**
 * GET /daily-routines/tasks/{id} returns the bare task: no recurrence pattern,
 * no reminder and the category as a plain string. The calendar entry carries
 * frequency, reminder and category; the pattern details are recovered from the
 * occurrence date (monthly/yearly) and from the routine's occurrences in
 * `occurrenceRangeOf` (weekly).
 */
export function routineForEdit(
	full: any,
	entry: RoutineEntry,
	occurrences: RoutineEntry[] = [],
): any {
	const routine: any = {
		...full,
		title: full.occurrence?.title ?? full.title,
		description: full.occurrence?.description ?? full.description,
		scheduled_time: entry.time ?? full.scheduled_time ?? null,
		scheduled_date: entry.date ?? full.scheduled_date ?? null,
		durationMin: entry.duration_min ?? full.approximately_time ?? undefined,
		routine_category: entry.routine_category ?? full.routine_category,
		routine_labels: entry.routine_labels ?? full.routine_labels,
		reminder_min: entry.reminder_min ?? null,
		comments_count: entry.comments_count ?? full.comments_count,
	};
	const frequency = entry.frequency;
	if (!frequency || frequency === 'NONE' || !entry.date) return routine;

	const date = parseIsoDate(entry.date);
	const weekdays = new Set<number>([dowIndex(entry.date)]);
	for (const e of occurrences) {
		if (e.task_id === entry.task_id && e.date) weekdays.add(dowIndex(e.date));
	}
	routine.recurrence = {
		frequency,
		days_of_week:
			frequency === 'WEEKLY'
				? [...weekdays].sort().map((i) => DOW_KEYS[i])
				: [],
		day_of_frequency: ['MONTHLY', 'YEARLY'].includes(frequency)
			? date.getDate()
			: undefined,
		month: frequency === 'YEARLY' ? date.getMonth() : undefined,
		reminder_min: entry.reminder_min ?? null,
		reminder_alarm: full.recurrence?.reminder_alarm,
	};
	return routine;
}

export function routineDraftFrom(
	r: any,
	today: string,
	userLabels: RoutineLabel[] = [],
): RoutineDraft {
	const taskTime = parseTimeStr(r.scheduled_time);
	return {
		id: r.id ?? null,
		title: r.title ?? '',
		description: r.description ?? '',
		labelIds: effectiveLabels(r, userLabels)
			.map((l) => l.id)
			.filter((id) => id > 0),
		timeH: r.time?.h ?? r.recurrence?.time?.hours ?? taskTime?.h ?? 9,
		timeM: r.time?.m ?? r.recurrence?.time?.minutes ?? taskTime?.m ?? 0,
		durationMin: r.recurrence?.duration_min ?? r.durationMin ?? 30,
		frequency: (r.recurrence?.frequency ??
			r.frequency ??
			'NONE') as RoutineFrequency,
		interval: r.recurrence?.interval ?? null,
		daysOfWeek: dowsToIndices(r.recurrence?.days_of_week ?? []),
		dayOfMonth: r.recurrence?.day_of_frequency ?? new Date().getDate(),
		month: r.recurrence?.month ?? 0,
		reminderMin: r.recurrence?.reminder_min ?? r.reminder_min ?? null,
		reminderAlarm: r.recurrence?.reminder_alarm ?? r.reminder_alarm ?? true,
		unscheduled: isUnscheduledDraft(r),
		scheduledDate: r.scheduled_date ?? r._draftDate ?? r.date ?? today,
	};
}

function recurrenceOf(draft: RoutineDraft) {
	return {
		frequency: draft.frequency,
		interval: draft.interval || null,
		days_of_week:
			draft.frequency === 'WEEKLY'
				? [...draft.daysOfWeek].sort().map((i) => DOW_KEYS[i])
				: null,
		day_of_frequency: ['MONTHLY', 'YEARLY'].includes(draft.frequency)
			? draft.dayOfMonth
			: null,
		month: draft.frequency === 'YEARLY' ? draft.month : null,
		time: { hours: draft.timeH, minutes: draft.timeM },
		duration_min: draft.durationMin,
		reminder_min: draft.reminderMin,
		reminder_alarm: draft.reminderAlarm,
	};
}

/**
 * Body for PUT /daily-routines/tasks/{id}. The reminder is stored on the
 * recurrence pattern only, and a non-recurring save removes the pattern, so a
 * reminder is sent for repeating routines only.
 *
 * `original` is the draft an edit started from. Its pattern is rebuilt from a
 * few weeks of occurrences and can be incomplete, so the recurrence is sent
 * only when a recurrence field changed; without it the server keeps the pattern.
 */
export function buildRoutinePayload(
	draft: RoutineDraft,
	today: string,
	original?: RoutineDraft,
	scope?: RoutineScope,
): any {
	const isRecurring = draft.frequency !== 'NONE';
	const isUnscheduled = !isRecurring && !!draft.unscheduled;
	const payload: any = {
		title: draft.title,
		description: draft.description,
		is_daily_routine: true,
		is_recurring: isRecurring,
	};
	if (
		!original ||
		JSON.stringify(draft.labelIds) !== JSON.stringify(original.labelIds)
	)
		payload.routine_label_ids = draft.labelIds;
	if (isRecurring) {
		const recurrence = recurrenceOf(draft);
		if (scope === 'single') {
			payload.scheduled_time = { hours: draft.timeH, minutes: draft.timeM };
		} else if (
			!original ||
			JSON.stringify(recurrence) !== JSON.stringify(recurrenceOf(original))
		)
			payload.recurrence = recurrence;
		// Mirror duration onto the task so it stays the single source of truth
		// (day-view resize writes here too); the pattern's duration_min is legacy.
		payload.approximately_time = draft.durationMin;
	} else if (isUnscheduled) {
		payload.unscheduled = true;
	} else {
		payload.scheduled_date = draft.scheduledDate || today;
		payload.scheduled_time = { hours: draft.timeH, minutes: draft.timeM };
		// Duration of a one-off routine lives on the task (approximately_time),
		// not on a recurrence pattern — send it so the block sizes correctly
		// and the edit modal can read it back.
		payload.approximately_time = draft.durationMin;
	}
	return payload;
}

export function recurrenceChanged(
	draft: RoutineDraft,
	original: RoutineDraft,
): boolean {
	const key = (d: RoutineDraft) => {
		const { frequency, interval, days_of_week, day_of_frequency, month } =
			recurrenceOf(d);
		return JSON.stringify([
			frequency,
			interval,
			days_of_week,
			day_of_frequency,
			month,
		]);
	};
	return key(draft) !== key(original);
}

export function versionedFieldsChanged(
	draft: RoutineDraft,
	original: RoutineDraft,
): boolean {
	return (
		draft.title !== original.title ||
		draft.description !== original.description ||
		JSON.stringify(draft.labelIds) !== JSON.stringify(original.labelIds) ||
		draft.timeH !== original.timeH ||
		draft.timeM !== original.timeM ||
		draft.durationMin !== original.durationMin ||
		draft.reminderMin !== original.reminderMin ||
		draft.reminderAlarm !== original.reminderAlarm ||
		recurrenceChanged(draft, original)
	);
}

export function needsScopeChoice(
	draft: RoutineDraft,
	original: RoutineDraft,
): boolean {
	return (
		draft.id != null &&
		original.frequency !== 'NONE' &&
		versionedFieldsChanged(draft, original)
	);
}

export interface ScopeOption {
	scope: RoutineScope;
	disabled: boolean;
}

export function scopeOptions(recurrenceWasChanged: boolean): ScopeOption[] {
	return [
		{ scope: 'single', disabled: recurrenceWasChanged },
		{ scope: 'following', disabled: false },
		{ scope: 'all', disabled: false },
	];
}

export interface DeleteChoice {
	scope: RoutineScope;
	warnComments: boolean;
}

export function deleteChoices(
	recurring: boolean,
	commentsCount: number,
): DeleteChoice[] {
	if (!recurring) return [{ scope: 'all', warnComments: commentsCount > 0 }];
	return [
		{ scope: 'single', warnComments: false },
		{ scope: 'following', warnComments: false },
		{ scope: 'all', warnComments: commentsCount > 0 },
	];
}

export function isStaleSeriesError(error: unknown): boolean {
	return (error as any)?.response?.status === 409;
}

export function newOpId(): string {
	return crypto.randomUUID();
}
