/** TM-1142: the "blocked" flag of a task, its tooltip and the form's edit tracking. */
import { currentLocale, t } from '@/i18n';

export const BLOCKED_REASON_MAX = 500;

interface BlockedLike {
	blocked?: boolean;
	blocked_at?: string | null;
	blocked_reason?: string | null;
}

/** "Blocked since 28 Nov: waiting for keys"; the date or the reason are left out when unknown. */
export const blockedTitle = (
	task: BlockedLike | null | undefined,
	locale: string = currentLocale(),
): string => {
	if (!task?.blocked) return '';
	const at = task.blocked_at ? new Date(task.blocked_at) : null;
	const since =
		at && !Number.isNaN(at.getTime())
			? t('tasks.blockedBadge.since', {
					date: new Intl.DateTimeFormat(locale, {
						day: 'numeric',
						month: 'short',
					}).format(at),
				})
			: t('tasks.blockedBadge.label');
	const reason = task.blocked_reason?.trim();
	return reason ? `${since}: ${reason}` : since;
};

/**
 * The flag fields a form save may send. The form autosaves its whole snapshot through PUT, so the flag goes out only
 * after the person changed it in this form: an unrelated edit must not undo someone else's block or unblock.
 */
export const blockedPayload = (
	edited: { blocked: boolean; reason: string },
	touched: { blocked: boolean; reason: boolean },
): { blocked?: boolean; blocked_reason?: string } => {
	const payload: { blocked?: boolean; blocked_reason?: string } = {};
	if (touched.blocked) payload.blocked = edited.blocked;
	if (touched.reason && edited.blocked) {
		payload.blocked_reason = edited.reason.trim();
	}
	return payload;
};

/**
 * Marks kept on the form value itself, so every snapshot (debounced autosave, queued snapshots, the save on close)
 * and every recovered draft carries them: whether the person changed the flag or the reason in this form.
 */
export const BLOCKED_TOUCHED = 'blocked_touched';
export const BLOCKED_REASON_TOUCHED = 'blocked_reason_touched';

const BLOCKED_KEYS = [
	'blocked',
	'blocked_at',
	'blocked_reason',
	'blocked_by',
	BLOCKED_TOUCHED,
	BLOCKED_REASON_TOUCHED,
];

/**
 * The request body for a form save: the read-only flag fields and the marks are dropped, and the flag or reason
 * go out only when the snapshot says the person changed them.
 */
export const withBlockedEdits = <T extends Record<string, any>>(
	snapshot: T,
): T => {
	const body: Record<string, any> = { ...snapshot };
	const edited = {
		blocked: !!snapshot.blocked,
		reason:
			typeof snapshot.blocked_reason === 'string'
				? snapshot.blocked_reason
				: '',
	};
	const touched = {
		blocked: !!snapshot[BLOCKED_TOUCHED],
		reason: !!snapshot[BLOCKED_REASON_TOUCHED],
	};
	for (const key of BLOCKED_KEYS) delete body[key];
	return { ...body, ...blockedPayload(edited, touched) } as T;
};

/**
 * After a save succeeded, drops the marks it delivered, unless the person changed the value again meanwhile.
 * Must run against the form before the server answer is merged in.
 */
export const sentBlockedEdits = (
	current: Record<string, any>,
	sent: Record<string, any>,
): string[] => {
	const delivered: string[] = [];
	if (sent[BLOCKED_TOUCHED] && !!current.blocked === !!sent.blocked)
		delivered.push(BLOCKED_TOUCHED);
	if (
		sent[BLOCKED_REASON_TOUCHED] &&
		(current.blocked_reason ?? '') === (sent.blocked_reason ?? '')
	)
		delivered.push(BLOCKED_REASON_TOUCHED);
	return delivered;
};
