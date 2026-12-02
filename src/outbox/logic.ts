import type {
	OutboxChannel,
	OutboxContextMessage,
	OutboxItem,
	OutboxState,
} from './types';

export interface CompressedContext {
	mode: 'all' | 'compressed';
	head: OutboxContextMessage[];
	middle: OutboxContextMessage[];
	tail: OutboxContextMessage[];
}

const ALLOWED_DEEP_LINK_SCHEMES = new Set([
	'https:',
	'http:',
	'tg:',
	'slack:',
	'mailto:',
]);

export const isSafeDeepLink = (raw: string | undefined | null): boolean => {
	if (!raw) return false;
	const trimmed = raw.trim();
	if (!trimmed || /\s/.test(trimmed)) return false;
	try {
		const parsed = new URL(trimmed);
		return ALLOWED_DEEP_LINK_SCHEMES.has(parsed.protocol.toLowerCase());
	} catch {
		return false;
	}
};

export const compressContextMessages = (
	messages: OutboxContextMessage[],
	expandedAll: boolean,
): CompressedContext => {
	if (messages.length <= 10 || expandedAll) {
		return { mode: 'all', head: messages, middle: [], tail: [] };
	}
	const head = messages.slice(0, 5);
	const tailStart = messages.length - 5;
	const middle = messages.slice(5, tailStart);
	const tail = messages.slice(tailStart);
	return { mode: 'compressed', head, middle, tail };
};

export const computeSnoozeUntil = (
	preset: '2h' | 'tomorrow10',
	nowMs = Date.now(),
): number => {
	if (preset === '2h') {
		return nowMs + 2 * 3_600_000;
	}
	const dt = new Date(nowMs);
	dt.setDate(dt.getDate() + 1);
	dt.setHours(10, 0, 0, 0);
	return dt.getTime();
};

export const formatSnoozeClock = (epochMs: number, locale = 'en'): string => {
	const d = new Date(epochMs);
	return d.toLocaleTimeString(locale === 'ru' ? 'ru-RU' : 'en-US', {
		hour: '2-digit',
		minute: '2-digit',
		hour12: false,
	});
};

export const channelDisplayName = (channel: OutboxChannel): string => {
	switch (channel) {
		case 'telegram':
			return 'Telegram';
		case 'jira':
			return 'Jira';
		case 'gitlab':
			return 'GitLab';
		case 'rocketchat':
			return 'Rocket.Chat';
		case 'slack':
			return 'Slack';
		case 'email':
			return 'Email';
		default:
			return 'App';
	}
};

export const channelBadgeCode = (channel: OutboxChannel): string => {
	switch (channel) {
		case 'telegram':
			return 'TG';
		case 'jira':
			return 'J';
		case 'gitlab':
			return 'GL';
		case 'rocketchat':
			return 'RC';
		case 'slack':
			return 'SL';
		case 'email':
			return '@';
		default:
			return 'APP';
	}
};

export const nextSelectedId = (
	items: OutboxItem[],
	tab: OutboxState,
	currentId: string | null,
): string | null => {
	const inTab = items.filter((item) => item.state === tab);
	if (!inTab.length) return null;
	if (currentId && inTab.some((item) => item.id === currentId)) {
		return currentId;
	}
	return inTab[0].id;
};

export const stepSelectedId = (
	items: OutboxItem[],
	tab: OutboxState,
	currentId: string | null,
	direction: 1 | -1,
): string | null => {
	const inTab = items.filter((item) => item.state === tab);
	if (!inTab.length) return null;
	const idx = currentId ? inTab.findIndex((item) => item.id === currentId) : -1;
	if (idx === -1) return inTab[0].id;
	const nextIdx = (idx + direction + inTab.length) % inTab.length;
	return inTab[nextIdx].id;
};

export const isEditableElement = (target: EventTarget | null): boolean => {
	if (!target || typeof target !== 'object') return false;
	const el = target as { tagName?: string; isContentEditable?: boolean };
	const tag = el.tagName?.toUpperCase() ?? '';
	return (
		tag === 'INPUT' ||
		tag === 'TEXTAREA' ||
		tag === 'SELECT' ||
		Boolean(el.isContentEditable)
	);
};
