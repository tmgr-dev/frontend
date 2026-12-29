import { isAbortError } from './apiError';
import {
	hasMyPersonaAssignee,
	hasPersonaAssignee,
	type PersonaAssignee,
} from './personas';
import { matchesPriorityFilter, sortByPriority } from './priority';
import { createAbortableScope, createRequestSequence } from './requestSequence';

export const MY_PERSONAS_FILTER = 'mine';

export function createBoardLoader<T>(
	fetch: (signal: AbortSignal) => Promise<T>,
	apply: (value: T) => void,
	error: (error: unknown) => void,
	busy: (value: boolean) => void,
) {
	const sequence = createRequestSequence();
	const abortScope = createAbortableScope();
	let timer: ReturnType<typeof setTimeout> | undefined;
	let disposed = false;
	const run = async () => {
		if (disposed) return;
		clearTimeout(timer);
		const request = sequence.begin();
		const signal = abortScope.nextSignal();
		busy(true);
		try {
			const value = await fetch(signal);
			if (!signal.aborted && sequence.isCurrent(request)) apply(value);
		} catch (cause) {
			if (isAbortError(cause) || signal.aborted) return;
			if (sequence.isCurrent(request)) error(cause);
		} finally {
			if (sequence.isCurrent(request)) busy(false);
		}
	};
	return {
		run,
		schedule() {
			if (disposed) return;
			sequence.begin();
			abortScope.abort();
			clearTimeout(timer);
			timer = setTimeout(() => {
				void run();
			}, 300);
		},
		dispose() {
			disposed = true;
			clearTimeout(timer);
			abortScope.dispose();
			sequence.dispose();
		},
	};
}

export function filterBoardTasks<
	T extends {
		project_category_id?: number | string;
		assignees?: Array<{ id: number }>;
		persona_assignees?: PersonaAssignee[];
		priority?: string | null;
		blocked?: boolean;
	},
>(
	tasks: T[],
	filter: {
		selectedUser?: number;
		selectedCategory?: number;
		selectedPersona?: string;
		myUserId?: number | null;
		selectedPriorities?: string[];
		prioritySort?: boolean;
		onlyBlocked?: boolean;
	},
) {
	const matching = tasks.filter(
		(task) =>
			(!filter.selectedUser ||
				task.assignees?.some(
					(user) => Number(user.id) === Number(filter.selectedUser),
				)) &&
			(!filter.selectedPersona ||
				(filter.selectedPersona === MY_PERSONAS_FILTER
					? hasMyPersonaAssignee(task, filter.myUserId)
					: hasPersonaAssignee(task, filter.selectedPersona))) &&
			(!filter.selectedCategory ||
				Number(task.project_category_id) === Number(filter.selectedCategory)) &&
			matchesPriorityFilter(task, filter.selectedPriorities ?? []) &&
			(!filter.onlyBlocked || !!task.blocked),
	);
	return filter.prioritySort ? sortByPriority(matching) : matching;
}
