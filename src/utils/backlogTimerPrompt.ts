/**
 * Starting a timer on a task that still sits in a backlog ("default" type) status is
 * almost always a mistake, so every start entry point (task form, list, board card)
 * offers to move it to the first active status that counts as in progress. This is the
 * shared decision + copy.
 *
 * TM-1135: a board can mark active columns such as Ready or Review as queues. When every
 * active column is a queue, the prompt has no target: the task stays where it is and the
 * person is told to move it to the column they work in, instead of being sent to a queue.
 */
import { t } from '@/i18n';
import { countsAsInProgress } from '@/utils/wipLimit';

export interface PromptStatus {
	id: number;
	name: string;
	type: string;
	pivot?: { counts_in_progress?: boolean } | null;
}

export interface BacklogTimerPrompt<S extends PromptStatus = PromptStatus> {
	/** null: no column counts as in progress, so nothing is offered and the status stays. */
	targetStatus: S | null;
	title: string;
	message: string;
}

export function backlogTimerPrompt<S extends PromptStatus>(
	task: { title?: string | null; status_id?: number | null },
	statuses: S[] | null | undefined,
): BacklogTimerPrompt<S> | null {
	if (!statuses || task.status_id == null) return null;
	const current = statuses.find((s) => s.id === task.status_id);
	if (!current || current.type !== 'default') return null;
	if (!statuses.some((s) => s.type === 'active')) return null;
	const targetStatus = statuses.find((s) => countsAsInProgress(s));
	if (!targetStatus) {
		return {
			targetStatus: null,
			title: t('tasks.helpers.backlogTimer.title'),
			message: t('tasks.helpers.backlogTimer.noTargetMessage', {
				title: task.title ?? '',
			}),
		};
	}
	return {
		targetStatus,
		title: t('tasks.helpers.backlogTimer.title'),
		message: t('tasks.helpers.backlogTimer.message', {
			title: task.title ?? '',
			status: targetStatus.name,
		}),
	};
}
