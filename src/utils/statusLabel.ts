import { currentLocale, t } from '@/i18n';

const DEFAULT_STATUS_KEYS: Record<string, string> = {
	backlog: 'board.defaultStatuses.backlog',
	'in progress': 'board.defaultStatuses.inProgress',
	done: 'board.defaultStatuses.done',
	archived: 'board.defaultStatuses.archived',
};

export function formatStatusName(name?: string | null): string {
	if (!name) return '';
	if (currentLocale() === 'en') return name;
	const key = DEFAULT_STATUS_KEYS[name.trim().toLowerCase()];
	return key ? t(key) : name;
}
