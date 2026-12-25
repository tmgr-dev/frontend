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
	modelInstalled: boolean;
	liveCaptionsEnabled: boolean;
}

export interface StatusPoll {
	state: 'idle' | 'recording' | 'transcribing';
	recordingId: string | null;
	elapsedMs: number;
	micLevel: number;
	systemLevel: number;
	muted?: boolean;
	trackError?: string | null;
	modelInstalled?: boolean;
	liveCaptionsEnabled?: boolean;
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
	modelInstalled: false,
	liveCaptionsEnabled: true,
};

const clamp01 = (value: number): number =>
	Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;

export const percentOf = (doneMs: number, totalMs: number): number =>
	totalMs > 0
		? Math.min(100, Math.max(0, Math.floor((doneMs / totalMs) * 100)))
		: 0;

const fromStatus = (state: OverlayState, status: StatusPoll): OverlayState => {
	const modelInstalled = status.modelInstalled ?? state.modelInstalled;
	const liveCaptionsEnabled =
		status.liveCaptionsEnabled ?? state.liveCaptionsEnabled;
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
			modelInstalled,
			liveCaptionsEnabled,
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
			modelInstalled,
			liveCaptionsEnabled,
		};
	}
	if (state.kind === 'recording') {
		return {
			...initialState,
			kind: 'done',
			recordingId: state.recordingId,
			modelInstalled,
			liveCaptionsEnabled,
		};
	}
	if (state.kind === 'transcribing') {
		return {
			...initialState,
			kind: 'done',
			recordingId: state.recordingId,
			hasTranscript: true,
			modelInstalled,
			liveCaptionsEnabled,
		};
	}
	if (
		modelInstalled === state.modelInstalled &&
		liveCaptionsEnabled === state.liveCaptionsEnabled
	) {
		return state;
	}
	return {
		...state,
		modelInstalled,
		liveCaptionsEnabled,
	};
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
				modelInstalled: state.modelInstalled,
				liveCaptionsEnabled: state.liveCaptionsEnabled,
			};
		case 'done':
			return {
				...initialState,
				kind: 'done',
				recordingId: progress.id,
				hasTranscript: true,
				modelInstalled: state.modelInstalled,
				liveCaptionsEnabled: state.liveCaptionsEnabled,
			};
		case 'failed':
			return {
				...initialState,
				kind: 'error',
				recordingId: progress.id,
				message: progress.error || 'Transcription failed',
				modelInstalled: state.modelInstalled,
				liveCaptionsEnabled: state.liveCaptionsEnabled,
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
						modelInstalled: state.modelInstalled,
						liveCaptionsEnabled: state.liveCaptionsEnabled,
					}
				: {
						...initialState,
						kind: 'done',
						recordingId: event.id,
						modelInstalled: state.modelInstalled,
						liveCaptionsEnabled: state.liveCaptionsEnabled,
					};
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

export type NoteTag = 'task' | 'decision' | 'clarify' | 'dig';

export interface NoteChipMeta {
	tag: NoteTag;
	icon: string;
	labelKey: string;
	tooltipKey: string;
}

export const NOTE_CHIPS: readonly NoteChipMeta[] = [
	{
		tag: 'task',
		icon: '✅',
		labelKey: 'meetings.recorder.overlay.tags.task',
		tooltipKey: 'meetings.recorder.overlay.tags.taskTip',
	},
	{
		tag: 'decision',
		icon: '⚡',
		labelKey: 'meetings.recorder.overlay.tags.decision',
		tooltipKey: 'meetings.recorder.overlay.tags.decisionTip',
	},
	{
		tag: 'clarify',
		icon: '❓',
		labelKey: 'meetings.recorder.overlay.tags.clarify',
		tooltipKey: 'meetings.recorder.overlay.tags.clarifyTip',
	},
	{
		tag: 'dig',
		icon: '🔍',
		labelKey: 'meetings.recorder.overlay.tags.dig',
		tooltipKey: 'meetings.recorder.overlay.tags.digTip',
	},
] as const;

export const noteTagIcon = (
	tag: NoteTag | string | null | undefined,
): string =>
	tag === 'copilot'
		? '✨'
		: (NOTE_CHIPS.find((c) => c.tag === tag)?.icon ?? '🔖');

export const toggleTag = (
	current: NoteTag | null,
	next: NoteTag,
): NoteTag | null => (current === next ? null : next);

export interface OverlayNote {
	tMs: number;
	text: string;
	tag: NoteTag | string | null;
}

export interface LiveCaption {
	id: number;
	recordingId: string;
	startMs: number;
	endMs: number;
	speaker: 'you' | 'others';
	text: string;
}

export const formatNoteLine = (note: OverlayNote): string =>
	`[${formatClock(note.tMs)}] ${noteTagIcon(note.tag)} ${note.text.trim()}`;

export const sortLiveCaptions = (captions: LiveCaption[]): LiveCaption[] =>
	[...captions].sort((a, b) => a.startMs - b.startMs || a.id - b.id);
