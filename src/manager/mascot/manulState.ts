import type { VoiceAgentState, VoiceCallPhase } from '../voice/types';

export type ManulState =
	| 'idle'
	| 'working'
	| 'needs_answer'
	| 'shipped'
	| 'error'
	| 'thinking'
	| 'swarm'
	| 'sleeping'
	| 'screen_assist'
	| 'listening'
	| 'speaking';

export interface ManulSnapshot {
	voicePhase: VoiceCallPhase;
	voiceAgentState: VoiceAgentState;
	screenAssistActive: boolean;
	openDecisionsCount: number;
	activeWorkingCount: number;
	thinkingActive: boolean;
	lastErrorAtMs: number | null;
	lastShippedAtMs: number | null;
	lastActivityAtMs: number;
	nowMs: number;
}

export interface ManulTrackerState {
	state: ManulState;
	enteredAtMs: number;
	lastErrorShownAtMs: number | null;
	lastErrorEventAtMs: number | null;
	lastShippedShownAtMs: number | null;
	lastShippedEventAtMs: number | null;
	lastOpenDecisionsCount: number;
	needsAnswerUntilMs: number | null;
}

export const MANUL_ERROR_WINDOW_MS = 10_000;
export const MANUL_SHIPPED_WINDOW_MS = 8_000;
export const MANUL_NEEDS_ANSWER_WINDOW_MS = 15_000;
export const MANUL_BURST_COOLDOWN_MS = 20_000;
export const MANUL_SLEEP_AFTER_MS = 3 * 60_000;
export const MANUL_MIN_DWELL_MS = 3_500;
export const MANUL_SWARM_THRESHOLD = 3;

const IMMEDIATE_OVERRIDE_STATES: ReadonlySet<ManulState> = new Set([
	'screen_assist',
	'speaking',
	'listening',
	'needs_answer',
]);

export function createManulTracker(nowMs: number): ManulTrackerState {
	return {
		state: 'idle',
		enteredAtMs: nowMs,
		lastErrorShownAtMs: null,
		lastErrorEventAtMs: null,
		lastShippedShownAtMs: null,
		lastShippedEventAtMs: null,
		lastOpenDecisionsCount: 0,
		needsAnswerUntilMs: null,
	};
}

export function isImmediateOverrideState(state: ManulState): boolean {
	return IMMEDIATE_OVERRIDE_STATES.has(state);
}

function syncDecisionBurst(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): { lastOpenDecisionsCount: number; needsAnswerUntilMs: number | null } {
	const count = Math.max(0, snap.openDecisionsCount);
	let needsAnswerUntilMs = prev.needsAnswerUntilMs;

	if (count === 0) {
		needsAnswerUntilMs = null;
	} else if (count > prev.lastOpenDecisionsCount) {
		needsAnswerUntilMs = snap.nowMs + MANUL_NEEDS_ANSWER_WINDOW_MS;
	} else if (
		needsAnswerUntilMs !== null &&
		(snap.nowMs >= needsAnswerUntilMs ||
			snap.nowMs < needsAnswerUntilMs - MANUL_NEEDS_ANSWER_WINDOW_MS)
	) {
		needsAnswerUntilMs = null;
	}

	return {
		lastOpenDecisionsCount: count,
		needsAnswerUntilMs,
	};
}

function isNeedsAnswerEligible(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): boolean {
	const count = Math.max(0, snap.openDecisionsCount);
	if (count === 0) return false;
	if (count > prev.lastOpenDecisionsCount) return true;
	if (prev.needsAnswerUntilMs === null) return false;
	return (
		snap.nowMs < prev.needsAnswerUntilMs &&
		snap.nowMs >= prev.needsAnswerUntilMs - MANUL_NEEDS_ANSWER_WINDOW_MS
	);
}

function isErrorEligible(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): boolean {
	if (prev.lastErrorEventAtMs !== null) {
		const activeAge = snap.nowMs - prev.lastErrorEventAtMs;
		if (activeAge >= 0 && activeAge <= MANUL_ERROR_WINDOW_MS) {
			return true;
		}
	}
	if (snap.lastErrorAtMs === null) return false;
	const age = snap.nowMs - snap.lastErrorAtMs;
	if (age < 0 || age > MANUL_ERROR_WINDOW_MS) return false;
	if (prev.lastErrorShownAtMs === null) return true;
	return snap.nowMs - prev.lastErrorShownAtMs >= MANUL_BURST_COOLDOWN_MS;
}

function isShippedEligible(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): boolean {
	if (prev.lastShippedEventAtMs !== null) {
		const activeAge = snap.nowMs - prev.lastShippedEventAtMs;
		if (activeAge >= 0 && activeAge <= MANUL_SHIPPED_WINDOW_MS) {
			return true;
		}
	}
	if (snap.lastShippedAtMs === null) return false;
	const age = snap.nowMs - snap.lastShippedAtMs;
	if (age < 0 || age > MANUL_SHIPPED_WINDOW_MS) return false;
	if (prev.lastShippedShownAtMs === null) return true;
	return snap.nowMs - prev.lastShippedShownAtMs >= MANUL_BURST_COOLDOWN_MS;
}

export function resolveCandidateManulState(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): ManulState {
	if (snap.screenAssistActive) {
		return 'screen_assist';
	}
	if (snap.voicePhase === 'connected') {
		return snap.voiceAgentState === 'speaking' ? 'speaking' : 'listening';
	}
	if (isNeedsAnswerEligible(prev, snap)) {
		return 'needs_answer';
	}
	if (isErrorEligible(prev, snap)) {
		return 'error';
	}
	if (isShippedEligible(prev, snap)) {
		return 'shipped';
	}
	if (snap.activeWorkingCount >= MANUL_SWARM_THRESHOLD) {
		return 'swarm';
	}
	if (snap.activeWorkingCount >= 1) {
		return 'working';
	}
	if (snap.thinkingActive) {
		return 'thinking';
	}
	if (snap.nowMs - snap.lastActivityAtMs > MANUL_SLEEP_AFTER_MS) {
		return 'sleeping';
	}
	return 'idle';
}

export function stepManulState(
	prev: ManulTrackerState,
	snap: ManulSnapshot,
): ManulTrackerState {
	const decisionBurst = syncDecisionBurst(prev, snap);
	const decisionChanged =
		decisionBurst.lastOpenDecisionsCount !== prev.lastOpenDecisionsCount ||
		decisionBurst.needsAnswerUntilMs !== prev.needsAnswerUntilMs;
	const synced: ManulTrackerState = decisionChanged
		? {
				...prev,
				lastOpenDecisionsCount: decisionBurst.lastOpenDecisionsCount,
				needsAnswerUntilMs: decisionBurst.needsAnswerUntilMs,
			}
		: prev;

	const candidate = resolveCandidateManulState(prev, snap);
	if (candidate === prev.state) {
		return synced;
	}

	const dwelledMs = snap.nowMs - prev.enteredAtMs;
	const leavingEndedNeedsAnswer =
		prev.state === 'needs_answer' && decisionBurst.needsAnswerUntilMs === null;
	if (
		!isImmediateOverrideState(candidate) &&
		!leavingEndedNeedsAnswer &&
		dwelledMs < MANUL_MIN_DWELL_MS
	) {
		return synced;
	}

	const next: ManulTrackerState = {
		...synced,
		state: candidate,
		enteredAtMs: snap.nowMs,
	};

	if (candidate === 'error' && snap.lastErrorAtMs !== null) {
		const activeWindowStillOpen =
			prev.lastErrorEventAtMs !== null &&
			snap.nowMs - prev.lastErrorEventAtMs >= 0 &&
			snap.nowMs - prev.lastErrorEventAtMs <= MANUL_ERROR_WINDOW_MS;
		if (!activeWindowStillOpen) {
			next.lastErrorShownAtMs = snap.nowMs;
			next.lastErrorEventAtMs = snap.lastErrorAtMs;
		}
	}

	if (candidate === 'shipped' && snap.lastShippedAtMs !== null) {
		const activeWindowStillOpen =
			prev.lastShippedEventAtMs !== null &&
			snap.nowMs - prev.lastShippedEventAtMs >= 0 &&
			snap.nowMs - prev.lastShippedEventAtMs <= MANUL_SHIPPED_WINDOW_MS;
		if (!activeWindowStillOpen) {
			next.lastShippedShownAtMs = snap.nowMs;
			next.lastShippedEventAtMs = snap.lastShippedAtMs;
		}
	}

	return next;
}
