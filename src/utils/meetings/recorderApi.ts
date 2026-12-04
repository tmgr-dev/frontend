export type RecorderState = 'idle' | 'recording' | 'transcribing';

export type RecordingStatus =
	'recording' | 'recorded' | 'transcribing' | 'done' | 'failed' | 'interrupted';

export interface RecorderStatus {
	supported: boolean;
	systemAudioSupported: boolean;
	state: RecorderState;
	recordingId: string | null;
	elapsedMs: number;
	micLevel: number;
	systemLevel: number;
	systemSilent: boolean;
	freeBytes: number;
	modelInstalled: boolean;
	model: string;
	trackError?: string | null;
}

export interface RecordingMeta {
	id: string;
	title: string;
	startedAt: number;
	durationMs: number;
	status: RecordingStatus;
	model: string;
	language: string;
	hasAudio: boolean;
	error: string | null;
	systemSilent: boolean;
}

export interface RecorderSegment {
	startMs: number;
	endMs: number;
	speaker: 'You' | 'Others';
	text: string;
}

export interface RecordingDetail {
	meta: RecordingMeta;
	segments: RecorderSegment[];
}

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

export const recorderTranscribe = (id: string): Promise<void> =>
	call<void>('recorder_transcribe', { id });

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
