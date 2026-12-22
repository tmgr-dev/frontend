import { reactive } from 'vue';
import type { AnswerDraft } from './answer';
import type { Answer, CardView } from './types';

export const UNDO_DELAY_MS = 4000;
export const UNDO_TICK_MS = 1000;

export interface PendingEntry<T = unknown> {
	cardId: string;
	payload: T;
	remainingSeconds: number;
	expiresAt: number;
}

export interface PendingSendQueue<T = unknown> {
	entries: Record<string, PendingEntry<T>>;
	schedule: (
		cardId: string,
		payload: T,
		onCommit: (payload: T) => void | Promise<void>,
		onCancel?: (payload: T) => void,
	) => boolean;
	cancel: (cardId: string) => T | null;
	has: (cardId: string) => boolean;
	get: (cardId: string) => PendingEntry<T> | null;
	pruneClosed: (isStillOpen: (cardId: string) => boolean) => void;
	clearAll: () => void;
}

interface TimerRecord<T> {
	timeout: ReturnType<typeof setTimeout>;
	interval: ReturnType<typeof setInterval>;
	payload: T;
	onCancel?: (payload: T) => void;
}

export const createPendingSendQueue = <T = unknown>(
	delayMs: number = UNDO_DELAY_MS,
): PendingSendQueue<T> => {
	const entries = reactive<Record<string, PendingEntry<T>>>({}) as Record<
		string,
		PendingEntry<T>
	>;
	const timers = new Map<string, TimerRecord<T>>();

	const cleanup = (cardId: string): TimerRecord<T> | null => {
		const record = timers.get(cardId);
		if (!record) return null;
		clearTimeout(record.timeout);
		clearInterval(record.interval);
		timers.delete(cardId);
		delete entries[cardId];
		return record;
	};

	const schedule = (
		cardId: string,
		payload: T,
		onCommit: (payload: T) => void | Promise<void>,
		onCancel?: (payload: T) => void,
	): boolean => {
		if (timers.has(cardId)) return false;
		const totalSeconds = Math.max(1, Math.ceil(delayMs / UNDO_TICK_MS));
		const expiresAt = Date.now() + delayMs;
		entries[cardId] = {
			cardId,
			payload,
			remainingSeconds: totalSeconds,
			expiresAt,
		};

		const interval = setInterval(() => {
			const entry = entries[cardId];
			if (!entry) return;
			const remaining = Math.ceil(
				(entry.expiresAt - Date.now()) / UNDO_TICK_MS,
			);
			entry.remainingSeconds = Math.max(1, remaining);
		}, UNDO_TICK_MS);

		const timeout = setTimeout(() => {
			const record = cleanup(cardId);
			if (!record) return;
			void onCommit(record.payload);
		}, delayMs);

		timers.set(cardId, { timeout, interval, payload, onCancel });
		return true;
	};

	const cancel = (cardId: string): T | null => {
		const record = cleanup(cardId);
		if (!record) return null;
		record.onCancel?.(record.payload);
		return record.payload;
	};

	const has = (cardId: string): boolean => timers.has(cardId);

	const get = (cardId: string): PendingEntry<T> | null =>
		entries[cardId] ?? null;

	const pruneClosed = (isStillOpen: (cardId: string) => boolean): void => {
		for (const cardId of Array.from(timers.keys())) {
			if (!isStillOpen(cardId)) {
				cancel(cardId);
			}
		}
	};

	const clearAll = (): void => {
		for (const cardId of Array.from(timers.keys())) {
			cancel(cardId);
		}
	};

	return {
		entries,
		schedule,
		cancel,
		has,
		get,
		pruneClosed,
		clearAll,
	};
};

export interface PendingDecisionPayload {
	card: CardView;
	draft: AnswerDraft;
	answer: Answer;
}

export interface PendingManagerPayload {
	answer: Answer;
	freeText?: string;
}

export interface PendingPopoverPayload {
	card: CardView;
	choice: string;
	answer: Answer;
}

export const decisionsPendingSend =
	createPendingSendQueue<PendingDecisionPayload>();

export const managerDecisionsPendingSend =
	createPendingSendQueue<PendingManagerPayload>();

export const popoverDecisionsPendingSend =
	createPendingSendQueue<PendingPopoverPayload>();
