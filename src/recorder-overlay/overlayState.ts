export type OverlayKind =
	'idle' | 'recording' | 'transcribing' | 'done' | 'error';

export interface OverlayState {
	kind: OverlayKind;
	recordingId: string | null;
	elapsedMs: number;
	micLevel: number;
	systemLevel: number;
	muted: boolean;
	percent: number;
	hasTranscript: boolean;
	message: string | null;
	trackError: string | null;
}

export interface StatusPoll {
	state: 'idle' | 'recording' | 'transcribing';
	recordingId: string | null;
	elapsedMs: number;
	micLevel: number;
	systemLevel: number;
	muted?: boolean;
	trackError?: string | null;
}

export interface ProgressPayload {
	id: string;
	phase: 'preparing' | 'transcribing' | 'done' | 'failed' | 'cancelled';
	doneMs: number;
	totalMs: number;
	error?: string | null;
}

export type OverlayEvent =
	| { type: 'status'; status: StatusPoll }
	| { type: 'progress'; progress: ProgressPayload }
	| { type: 'stopped'; id: string; transcribing: boolean }
	| { type: 'dismiss' };

export const initialState: OverlayState = {
	kind: 'idle',
	recordingId: null,
	elapsedMs: 0,
	micLevel: 0,
	systemLevel: 0,
	muted: false,
	percent: 0,
	hasTranscript: false,
	message: null,
	trackError: null,
};

const clamp01 = (value: number): number =>
	Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;

export const percentOf = (doneMs: number, totalMs: number): number =>
	totalMs > 0
		? Math.min(100, Math.max(0, Math.floor((doneMs / totalMs) * 100)))
		: 0;

const fromStatus = (state: OverlayState, status: StatusPoll): OverlayState => {
	if (status.state === 'recording') {
		const muted = status.muted === true;
		return {
			...initialState,
			kind: 'recording',
			recordingId: status.recordingId,
			elapsedMs: status.elapsedMs,
			micLevel: muted ? 0 : clamp01(status.micLevel),
			systemLevel: clamp01(status.systemLevel),
			muted,
			trackError: status.trackError ?? null,
		};
	}
	if (status.state === 'transcribing') {
		const same =
			state.kind === 'transcribing' && state.recordingId === status.recordingId;
		return {
			...initialState,
			kind: 'transcribing',
			recordingId: status.recordingId,
			percent: same ? state.percent : 0,
			hasTranscript: true,
		};
	}
	if (state.kind === 'recording') {
		return { ...initialState, kind: 'done', recordingId: state.recordingId };
	}
	if (state.kind === 'transcribing') {
		return {
			...initialState,
			kind: 'done',
			recordingId: state.recordingId,
			hasTranscript: true,
		};
	}
	return state;
};

const fromProgress = (
	state: OverlayState,
	progress: ProgressPayload,
): OverlayState => {
	if (state.kind === 'recording') {
		return state;
	}
	switch (progress.phase) {
		case 'preparing':
		case 'transcribing':
			return {
				...initialState,
				kind: 'transcribing',
				recordingId: progress.id,
				percent: percentOf(progress.doneMs, progress.totalMs),
				hasTranscript: true,
			};
		case 'done':
			return {
				...initialState,
				kind: 'done',
				recordingId: progress.id,
				hasTranscript: true,
			};
		case 'failed':
			return {
				...initialState,
				kind: 'error',
				recordingId: progress.id,
				message: progress.error || 'Transcription failed',
			};
		default:
			return initialState;
	}
};

export const reduce = (
	state: OverlayState,
	event: OverlayEvent,
): OverlayState => {
	switch (event.type) {
		case 'status':
			return fromStatus(state, event.status);
		case 'progress':
			return fromProgress(state, event.progress);
		case 'stopped':
			return event.transcribing
				? {
						...initialState,
						kind: 'transcribing',
						recordingId: event.id,
						hasTranscript: true,
					}
				: { ...initialState, kind: 'done', recordingId: event.id };
		default:
			return initialState;
	}
};

const pad = (value: number): string => String(value).padStart(2, '0');

export const formatClock = (ms: number): string => {
	const total = Math.max(0, Math.floor(ms / 1000));
	const hours = Math.floor(total / 3600);
	const minutes = Math.floor(total / 60) % 60;
	const seconds = total % 60;
	return hours > 0
		? `${hours}:${pad(minutes)}:${pad(seconds)}`
		: `${pad(minutes)}:${pad(seconds)}`;
};

export interface TranscriptLine {
	startMs: number;
	speaker: string;
	text: string;
}

export const copyText = (segments: TranscriptLine[]): string =>
	[...segments]
		.sort((a, b) => a.startMs - b.startMs)
		.map((s) => `[${formatClock(s.startMs)}] ${s.speaker}: ${s.text.trim()}`)
		.join('\n');

export type NoteTag = 'clarify' | 'task' | 'dig';

export const toggleTag = (
	current: NoteTag | null,
	next: NoteTag,
): NoteTag | null => (current === next ? null : next);
