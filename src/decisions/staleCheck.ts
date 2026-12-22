import { STILL_RELEVANT_PROMPT, canCheckCardStatus } from './answer';
import type { CardView } from './types';

export const STALE_THRESHOLD_MS = 8 * 60 * 60 * 1000;
export const BULK_CHECK_CONCURRENCY = 3;

export interface StaleCheckOptions {
	pendingIds?: ReadonlySet<string> | Record<string, unknown>;
	thresholdMs?: number;
}

export interface BulkCheckProgress {
	completed: number;
	total: number;
	succeeded: number;
	failed: number;
}

export interface BulkCheckState extends BulkCheckProgress {
	status: 'idle' | 'running' | 'done';
}

export interface BulkCheckResult {
	total: number;
	succeeded: number;
	failed: number;
	failedIds: string[];
}

export const IDLE_BULK_CHECK: BulkCheckState = {
	status: 'idle',
	completed: 0,
	total: 0,
	succeeded: 0,
	failed: 0,
};

const hasPendingId = (
	pendingIds: ReadonlySet<string> | Record<string, unknown> | undefined,
	id: string,
): boolean => {
	if (!pendingIds) return false;
	if (pendingIds instanceof Set) return pendingIds.has(id);
	return Boolean((pendingIds as Record<string, unknown>)[id]);
};

export const lastActivityMs = (card: CardView): number => {
	let latest = card.created_ms;
	if (card.updated_ms !== undefined && card.updated_ms > latest) {
		latest = card.updated_ms;
	}
	for (const message of card.messages) {
		if (message.created_ms > latest) latest = message.created_ms;
	}
	return latest;
};

export const hasUnansweredRecentStillRelevantCheck = (
	card: CardView,
	nowMs: number,
	thresholdMs: number = STALE_THRESHOLD_MS,
): boolean => {
	let latestCheckIndex = -1;
	let latestCheckMs = -Infinity;
	for (let i = 0; i < card.messages.length; i += 1) {
		const message = card.messages[i];
		if (
			message.author === 'owner' &&
			message.text.trim() === STILL_RELEVANT_PROMPT &&
			message.created_ms >= latestCheckMs
		) {
			latestCheckIndex = i;
			latestCheckMs = message.created_ms;
		}
	}
	if (latestCheckIndex < 0) return false;
	if (nowMs - latestCheckMs >= thresholdMs) return false;
	for (let i = 0; i < card.messages.length; i += 1) {
		const message = card.messages[i];
		if (
			message.author === 'agent' &&
			(message.created_ms > latestCheckMs ||
				(message.created_ms === latestCheckMs && i > latestCheckIndex))
		) {
			return false;
		}
	}
	return true;
};

export const isStaleForBulkCheck = (
	card: CardView,
	nowMs: number,
	options: StaleCheckOptions = {},
): boolean => {
	if (card.state !== 'open' && card.state !== 'deferred') return false;
	if (!canCheckCardStatus(card)) return false;
	if (hasPendingId(options.pendingIds, card.id)) return false;
	const thresholdMs = options.thresholdMs ?? STALE_THRESHOLD_MS;
	if (hasUnansweredRecentStillRelevantCheck(card, nowMs, thresholdMs)) {
		return false;
	}
	return lastActivityMs(card) <= nowMs - thresholdMs;
};

export const selectStaleCards = (
	cards: readonly CardView[],
	nowMs: number,
	options: StaleCheckOptions = {},
): CardView[] =>
	cards.filter((card) => isStaleForBulkCheck(card, nowMs, options));

export const runBulkStillRelevant = async (
	cardIds: readonly string[],
	send: (cardId: string) => Promise<void>,
	options: {
		concurrency?: number;
		onProgress?: (progress: BulkCheckProgress) => void;
	} = {},
): Promise<BulkCheckResult> => {
	const uniqueIds = Array.from(new Set(cardIds));
	const total = uniqueIds.length;
	if (total === 0) {
		return { total: 0, succeeded: 0, failed: 0, failedIds: [] };
	}
	const limit = Math.max(
		1,
		Math.min(options.concurrency ?? BULK_CHECK_CONCURRENCY, total),
	);
	let cursor = 0;
	let completed = 0;
	let succeeded = 0;
	let failed = 0;
	const failedIds: string[] = [];

	const worker = async () => {
		while (cursor < total) {
			const index = cursor;
			cursor += 1;
			const id = uniqueIds[index];
			try {
				await send(id);
				succeeded += 1;
			} catch {
				failed += 1;
				failedIds.push(id);
			} finally {
				completed += 1;
				options.onProgress?.({ completed, total, succeeded, failed });
			}
		}
	};

	await Promise.all(Array.from({ length: limit }, () => worker()));
	return { total, succeeded, failed, failedIds };
};
