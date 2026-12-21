import { isDecisionCardId } from './format';
import type { ChatMessage } from './types';

const SHORT_CARD_PREFIX_RE = /\bc_[0-9a-f]{8,31}\b/g;

const bodyMentionsCardPrefix = (bodyMd: string, cardId: string): boolean => {
	if (!bodyMd.includes('c_')) return false;
	SHORT_CARD_PREFIX_RE.lastIndex = 0;
	for (
		let match = SHORT_CARD_PREFIX_RE.exec(bodyMd);
		match;
		match = SHORT_CARD_PREFIX_RE.exec(bodyMd)
	) {
		if (cardId.startsWith(match[0])) return true;
	}
	return false;
};

export interface FocusRoomTarget {
	session: string;
	card_id?: string;
	created_at_ms?: number;
}

export const DEFAULT_FOCUS_WINDOW_MS = 10 * 60 * 1000;

export const normalizeFocusTarget = (raw: unknown): FocusRoomTarget | null => {
	if (typeof raw === 'string') {
		const session = raw.trim();
		return session ? { session } : null;
	}
	if (!raw || typeof raw !== 'object') return null;
	const obj = raw as Record<string, unknown>;
	const session = typeof obj.session === 'string' ? obj.session.trim() : '';
	if (!session) return null;
	const card_id =
		typeof obj.card_id === 'string' && obj.card_id.trim() !== ''
			? obj.card_id.trim()
			: undefined;
	const created_at_ms =
		typeof obj.created_at_ms === 'number' && Number.isFinite(obj.created_at_ms)
			? obj.created_at_ms
			: undefined;
	return {
		session,
		...(card_id ? { card_id } : {}),
		...(created_at_ms !== undefined ? { created_at_ms } : {}),
	};
};

export const findMessageForCard = (
	messages: ChatMessage[],
	target: { cardId?: string; createdAtMs?: number },
	windowMs = DEFAULT_FOCUS_WINDOW_MS,
): ChatMessage | null => {
	if (messages.length === 0) return null;

	const cardId = target.cardId?.trim();
	if (cardId) {
		const byMeta = messages.find(
			(m) => m.decision?.card_id === cardId || m.poll?.card_id === cardId,
		);
		if (byMeta) return byMeta;
		const byBody = messages.find(
			(m) => typeof m.body_md === 'string' && m.body_md.includes(cardId),
		);
		if (byBody) return byBody;
		if (isDecisionCardId(cardId)) {
			const byPrefix = messages.find(
				(m) =>
					typeof m.body_md === 'string' &&
					bodyMentionsCardPrefix(m.body_md, cardId),
			);
			if (byPrefix) return byPrefix;
		}
	}

	const createdAtMs = target.createdAtMs;
	if (typeof createdAtMs !== 'number' || !Number.isFinite(createdAtMs)) {
		return null;
	}

	let bestBefore: ChatMessage | null = null;
	let bestBeforeDelta = Infinity;
	let bestAfter: ChatMessage | null = null;
	let bestAfterDelta = Infinity;

	for (const msg of messages) {
		if (typeof msg.ts_ms !== 'number' || !Number.isFinite(msg.ts_ms)) continue;
		const delta = Math.abs(msg.ts_ms - createdAtMs);
		if (delta > windowMs) continue;
		if (msg.ts_ms <= createdAtMs) {
			if (delta < bestBeforeDelta) {
				bestBefore = msg;
				bestBeforeDelta = delta;
			}
		} else if (delta < bestAfterDelta) {
			bestAfter = msg;
			bestAfterDelta = delta;
		}
	}

	return bestBefore ?? bestAfter;
};

export interface PendingFocusJump {
	requestedKey: string;
	roomKey: string | null;
	cardId?: string;
	createdAtMs?: number;
	token: number;
	historyLoaded: boolean;
}

export const shouldCancelFocusJumpOnRoomChange = (
	pending: PendingFocusJump | null,
	nextActiveKey: string | null,
): boolean => {
	if (!pending) return false;
	if (!pending.historyLoaded) return false;
	return nextActiveKey !== pending.roomKey;
};

export const shouldCancelFocusJumpOnUserSelect = (
	pending: PendingFocusJump | null,
	selectedKey: string,
): boolean => {
	if (!pending) return false;
	return (
		selectedKey !== pending.requestedKey && selectedKey !== pending.roomKey
	);
};
