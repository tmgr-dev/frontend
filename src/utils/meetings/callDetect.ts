import type { ToastPayload } from '@/utils/toastTriggers';
import type { CallDetectedPayload } from './recorderApi';

export const CALL_SNOOZE_MS = 30 * 60 * 1000;

export interface CallSnoozeTracker {
	isSnoozed: (callId: string, nowMs?: number) => boolean;
	snooze: (callId: string, nowMs?: number) => void;
	clear: () => void;
}

export const createCallSnoozeTracker = (
	snoozeMs = CALL_SNOOZE_MS,
): CallSnoozeTracker => {
	const entries = new Map<string, number>();

	const prune = (nowMs: number) => {
		for (const [id, until] of entries.entries()) {
			if (until <= nowMs) entries.delete(id);
		}
	};

	return {
		isSnoozed: (callId: string, nowMs = Date.now()) => {
			prune(nowMs);
			const until = entries.get(callId);
			return until !== undefined && until > nowMs;
		},
		snooze: (callId: string, nowMs = Date.now()) => {
			const trimmed = callId.trim();
			if (!trimmed) return;
			prune(nowMs);
			entries.set(trimmed, nowMs + snoozeMs);
		},
		clear: () => {
			entries.clear();
		},
	};
};

export interface CallToastLabels {
	title: string;
	body: string;
	start: string;
	dismiss: string;
}

export const buildCallDetectedToast = (
	payload: CallDetectedPayload,
	labels: CallToastLabels,
): ToastPayload => ({
	id: `call-detect:${payload.callId}`,
	kind: 'agent',
	title: labels.title,
	body: labels.body,
	ttlMs: 25_000,
	actions: [
		{ id: 'call-record', label: labels.start, primary: true },
		{ id: 'call-dismiss', label: labels.dismiss },
	],
	data: {
		callId: payload.callId,
		appName: payload.appName,
	},
});
