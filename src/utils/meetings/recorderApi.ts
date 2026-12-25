export type RecorderState = 'idle' | 'recording' | 'transcribing';

export type RecordingStatus =
	'recording' | 'recorded' | 'transcribing' | 'done' | 'failed' | 'interrupted';

export interface AvailableSttModel {
	code: string;
	label: string;
	kind: 'local' | 'external';
}

export interface RecorderStatus {
	supported: boolean;
	systemAudioSupported: boolean;
	state: RecorderState;
	recordingId: string | null;
	elapsedMs: number;
	micLevel: number;
	systemLevel: number;
	systemSilent: boolean;
	muted: boolean;
	consentGiven: boolean;
	freeBytes: number;
	modelInstalled: boolean;
	model: string | null;
	availableModels?: AvailableSttModel[];
	trackError?: string | null;
}

export interface RecordingMeta {
	id: string;
	title: string;
	startedAt: number;
	durationMs: number;
	status: RecordingStatus;
	model: string | null;
	language: string | null;
	hasAudio: boolean;
	error: string | null;
	systemSilent: boolean;
	resumable: boolean;
	mutedRanges: MutedRange[];
}

export interface MutedRange {
	startMs: number;
	endMs: number;
}

export interface RecorderSegment {
	startMs: number;
	endMs: number;
	speaker: 'You' | 'Others';
	text: string;
}

export interface RecorderNote {
	tMs: number;
	text: string;
	tag: string | null;
}

export interface InsightsActionItem {
	text: string;
	owner: string | null;
	startMs: number | null;
}

export interface InsightsNoteSection {
	tMs: number;
	tag: string;
	text: string;
}

export interface RecorderInsights {
	generatedAt: number;
	model: string;
	source: string;
	remoteHost: string | null;
	language: string;
	summary: string;
	decisions: string[];
	actionItems: InsightsActionItem[];
	openQuestions: string[];
	noteSections: InsightsNoteSection[];
}

export interface RecordingDetail {
	meta: RecordingMeta;
	segments: RecorderSegment[];
	notes: RecorderNote[];
	insights: RecorderInsights | null;
	insightsStale: boolean;
}

export type LlmState =
	'ready' | 'starting' | 'remote' | 'notConfigured' | 'notInstalled';

export interface LlmStatus {
	state: LlmState;
	label: string;
	remoteHost: string | null;
}

export type ProcessPhase =
	'preparing' | 'mapping' | 'reducing' | 'done' | 'failed' | 'cancelled';

export interface ProcessProgress {
	id: string;
	phase: ProcessPhase;
	done: number;
	total: number;
	error: string | null;
}

export type NoteTag = 'clarify' | 'task' | 'dig';
export type ExportKind = 'md' | 'txt';

export type RecorderPhase =
	'preparing' | 'transcribing' | 'done' | 'failed' | 'cancelled';

export interface RecorderProgress {
	id: string;
	phase: RecorderPhase;
	doneMs: number;
	totalMs: number;
	error?: string;
}

export interface SelfTestResult {
	micPeak: number;
	systemPeak: number;
	systemSupported: boolean;
}

export const PROGRESS_EVENT = 'recorder://progress';
export const PROCESS_EVENT = 'recorder://process-progress';
export const OPEN_MEETINGS_EVENT = 'recorder://open-meetings';
export const OPEN_INSIGHTS_EVENT = 'recorder://open-insights';

type Invoke = <T>(
	command: string,
	args?: Record<string, unknown>,
) => Promise<T>;

const call = async <T>(
	command: string,
	args?: Record<string, unknown>,
): Promise<T> => {
	const core = await import('@tauri-apps/api/core');
	return (core.invoke as Invoke)<T>(command, args);
};

export const recorderStatus = (): Promise<RecorderStatus> =>
	call<RecorderStatus>('recorder_status');

export const recorderStart = (title?: string): Promise<RecordingMeta> =>
	call<RecordingMeta>('recorder_start', title ? { title } : {});

export const recorderStop = (): Promise<RecordingMeta> =>
	call<RecordingMeta>('recorder_stop');

export const recorderList = (): Promise<RecordingMeta[]> =>
	call<RecordingMeta[]>('recorder_list');

export const recorderGet = (id: string): Promise<RecordingDetail> =>
	call<RecordingDetail>('recorder_get', { id });

export const recorderTranscribe = (
	id: string,
	resume = false,
	model?: string | null,
): Promise<void> => {
	const args: Record<string, unknown> = { id };
	if (resume) args.resume = true;
	if (model) args.model = model;
	return call<void>('recorder_transcribe', args);
};

export const recorderNoteAdd = (
	text: string,
	tag: NoteTag | null,
): Promise<RecorderNote> =>
	call<RecorderNote>('recorder_note_add', { text, tag });

export const recorderSetMuted = (muted: boolean): Promise<void> =>
	call<void>('recorder_set_muted', { muted });

export const recorderSetConsent = (consent: boolean): Promise<void> =>
	call<void>('recorder_set_consent', { consent });

export const recorderExport = (
	id: string,
	kind: ExportKind,
): Promise<string | null> =>
	call<string | null>('recorder_export', { id, kind });

export const recorderLlmStatus = (): Promise<LlmStatus> =>
	call<LlmStatus>('recorder_llm_status');

export const recorderProcess = (
	id: string,
	confirmHost?: string | null,
): Promise<void> =>
	call<void>('recorder_process', confirmHost ? { id, confirmHost } : { id });

export const recorderProcessCancel = (): Promise<void> =>
	call<void>('recorder_process_cancel');

export const recorderCancel = (): Promise<void> =>
	call<void>('recorder_cancel');

export const recorderDelete = (id: string, audioOnly: boolean): Promise<void> =>
	call<void>('recorder_delete', { id, audioOnly });

export const recorderSelftest = (): Promise<SelfTestResult> =>
	call<SelfTestResult>('recorder_selftest');

export const listenProgress = async (
	callback: (progress: RecorderProgress) => void,
): Promise<() => void> => {
	const event = await import('@tauri-apps/api/event');
	return event.listen<RecorderProgress>(PROGRESS_EVENT, (message) =>
		callback(message.payload),
	);
};

export const listenProcess = async (
	callback: (progress: ProcessProgress) => void,
): Promise<() => void> => {
	const event = await import('@tauri-apps/api/event');
	return event.listen<ProcessProgress>(PROCESS_EVENT, (message) =>
		callback(message.payload),
	);
};

export const listenOpen = async (
	eventName: string,
	callback: (id: string) => void,
): Promise<() => void> => {
	const event = await import('@tauri-apps/api/event');
	return event.listen<{ id: string }>(eventName, (message) =>
		callback(message.payload.id),
	);
};
