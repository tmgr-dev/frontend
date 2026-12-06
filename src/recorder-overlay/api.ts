import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
	NoteTag,
	ProgressPayload,
	StatusPoll,
	TranscriptLine,
} from './overlayState';

export interface StopResult {
	id: string;
	transcribing: boolean;
}

export const status = () => invoke<StatusPoll>('recorder_status');

export const stop = () => invoke<StopResult>('recorder_overlay_stop');

export const setMuted = (muted: boolean) =>
	invoke<void>('recorder_set_muted', { muted });

export const addNote = (text: string, tag: NoteTag | null) =>
	invoke<unknown>('recorder_note_add', { text, tag });

export const cancel = () => invoke<void>('recorder_cancel');

export const hide = () => invoke<void>('recorder_overlay_hide');

export const resize = (collapsed: boolean) =>
	invoke<void>('recorder_overlay_resize', { collapsed });

export const focusNote = (focus: boolean) =>
	invoke<void>('recorder_overlay_focus_note', { focus });

export const open = (id: string, insights: boolean) =>
	invoke<void>('recorder_overlay_open', { id, insights });

export const segments = async (id: string): Promise<TranscriptLine[]> => {
	const detail = await invoke<{ segments: TranscriptLine[] }>('recorder_get', {
		id,
	});
	return detail.segments;
};

export const onProgress = (
	handler: (progress: ProgressPayload) => void,
): Promise<UnlistenFn> =>
	listen<ProgressPayload>('recorder://progress', (e) => handler(e.payload));

export const onVisible = (
	handler: (visible: boolean) => void,
): Promise<UnlistenFn> =>
	listen<boolean>('recorder-overlay://visible', (e) => handler(e.payload));
