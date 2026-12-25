import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
	LiveCaption,
	NoteTag,
	OverlayNote,
	ProgressPayload,
	StatusPoll,
	TranscriptLine,
} from './overlayState';

export interface StopResult {
	id: string;
	transcribing: boolean;
}

export interface OverlayRoomRef {
	kind: 'manager' | 'session' | 'plugin';
	machine: string;
	session?: string;
}

export interface OverlayChatSession {
	id: string;
	title: string;
	room: OverlayRoomRef;
	agent?: string | null;
	state?: string | null;
	lastTsMs: number;
	isManager: boolean;
}

export interface OverlayChatReply {
	id: string;
	sessionId: string;
	author: string;
	bodyMd: string;
	tsMs: number;
}

export const status = () => invoke<StatusPoll>('recorder_status');

export const stop = () => invoke<StopResult>('recorder_overlay_stop');

export const setMuted = (muted: boolean) =>
	invoke<void>('recorder_set_muted', { muted });

export const addNote = (text: string, tag: NoteTag | 'copilot' | null) =>
	invoke<OverlayNote>('recorder_note_add', { text, tag });

export const notesList = () => invoke<OverlayNote[]>('recorder_notes_list');

export const liveCaptions = () =>
	invoke<LiveCaption[]>('recorder_live_captions');

export const setLiveCaptions = (enabled: boolean) =>
	invoke<boolean>('recorder_set_live_captions', { enabled });

export const cancel = () => invoke<void>('recorder_cancel');

export const hide = () => invoke<void>('recorder_overlay_hide');

export const setExpanded = (expanded: boolean) =>
	invoke<void>('recorder_overlay_set_expanded', { expanded });

export const resize = (collapsed: boolean) => setExpanded(!collapsed);

export const focusNote = (focus: boolean) =>
	invoke<void>('recorder_overlay_focus_note', { focus });

export const open = (id: string, insights: boolean) =>
	invoke<void>('recorder_overlay_open', { id, insights });

export const listChatSessions = () =>
	invoke<OverlayChatSession[]>('recorder_overlay_list_sessions');

export const sendToChat = (
	room: OverlayRoomRef,
	bodyMd: string,
	options?: { sessionLabel?: string; question?: string },
) =>
	invoke<void>('recorder_overlay_send_to_chat', {
		room,
		bodyMd,
		sessionLabel: options?.sessionLabel ?? null,
		question: options?.question ?? null,
	});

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

export const onExpanded = (
	handler: (expanded: boolean) => void,
): Promise<UnlistenFn> =>
	listen<boolean>('recorder-overlay://expanded', (e) => handler(e.payload));

export const onLiveCaption = (
	handler: (caption: LiveCaption) => void,
): Promise<UnlistenFn> =>
	listen<LiveCaption>('recorder://live-caption', (e) => handler(e.payload));

export const onChatReply = (
	handler: (reply: OverlayChatReply) => void,
): Promise<UnlistenFn> =>
	listen<OverlayChatReply>('recorder-overlay://chat-reply', (e) =>
		handler(e.payload),
	);
