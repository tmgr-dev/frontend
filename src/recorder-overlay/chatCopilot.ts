import {
	formatClock,
	sortLiveCaptions,
	type LiveCaption,
	type OverlayNote,
} from './overlayState';

export const DEFAULT_RECENT_WINDOW_MS = 180_000;
export const DEFAULT_BOOKMARK_WINDOW_MS = 20_000;
export const COPILOT_NOTE_TAG = 'copilot';
export const MAX_COPILOT_NOTE_CHARS = 600;
const MAX_BOOKMARK_CHARS = 360;

export interface SessionWatermark {
	lastCaptionId: number;
	lastEndMs: number;
	lastNoteCount?: number;
}

export type WatermarkMap = Record<string, SessionWatermark>;

export type ChatContextMode =
	'delta' | 'recent' | 'full' | 'question-only' | 'empty';

export interface ChatPayloadPreview {
	mode: ChatContextMode;
	captions: LiveCaption[];
	notes: OverlayNote[];
	fromMs: number | null;
	toMs: number | null;
}

export interface ChatPayloadResult extends ChatPayloadPreview {
	bodyMd: string;
	nextWatermark: SessionWatermark | null;
}

const speakerLabel = (speaker: LiveCaption['speaker']): string =>
	speaker === 'you' ? 'You' : 'Others';

export const formatCaptionLine = (caption: LiveCaption): string =>
	`[${formatClock(caption.startMs)}] ${speakerLabel(caption.speaker)}: ${caption.text.trim()}`;

export const formatChatNoteLine = (note: OverlayNote): string => {
	const ts = `[${formatClock(note.tMs)}]`;
	const tag = note.tag ? ` [${note.tag}]` : '';
	return `- ${ts}${tag} ${note.text.trim()}`;
};

export const isCopilotNote = (note: OverlayNote): boolean =>
	note.tag === COPILOT_NOTE_TAG;

export const formatCopilotNoteText = (
	author: string,
	bodyMd: string,
	maxChars = MAX_COPILOT_NOTE_CHARS,
): string => {
	const cleanBody = bodyMd
		.replace(/\r\n/g, '\n')
		.replace(/\n{3,}/g, '\n\n')
		.trim();
	if (!cleanBody) return '';
	const cleanAuthor = author.trim();
	const combined = cleanAuthor ? `[${cleanAuthor}] ${cleanBody}` : cleanBody;
	if (combined.length <= maxChars) return combined;
	return `${combined.slice(0, Math.max(1, maxChars - 1)).trimEnd()}…`;
};

const timeBounds = (
	captions: LiveCaption[],
	notes: OverlayNote[],
): { fromMs: number | null; toMs: number | null } => {
	if (captions.length > 0) {
		return {
			fromMs: captions.reduce((min, c) => Math.min(min, c.startMs), Infinity),
			toMs: captions.reduce((max, c) => Math.max(max, c.endMs), 0),
		};
	}
	if (notes.length > 0) {
		return {
			fromMs: notes.reduce((min, n) => Math.min(min, n.tMs), Infinity),
			toMs: notes.reduce((max, n) => Math.max(max, n.tMs), 0),
		};
	}
	return { fromMs: null, toMs: null };
};

export const selectContextCaptions = (
	sessionId: string,
	captions: LiveCaption[],
	watermarks: WatermarkMap,
	fullMeeting: boolean,
	recentWindowMs = DEFAULT_RECENT_WINDOW_MS,
	notes: OverlayNote[] = [],
): ChatPayloadPreview => {
	const ordered = [...captions].sort((a, b) => a.id - b.id);
	if (ordered.length === 0 && notes.length === 0) {
		return { mode: 'empty', captions: [], notes: [], fromMs: null, toMs: null };
	}

	if (fullMeeting) {
		const selectedCaptions = sortLiveCaptions(ordered);
		const selectedNotes = notes.filter((n) => !isCopilotNote(n));
		if (selectedCaptions.length === 0 && selectedNotes.length === 0) {
			return {
				mode: 'empty',
				captions: [],
				notes: [],
				fromMs: null,
				toMs: null,
			};
		}
		const { fromMs, toMs } = timeBounds(selectedCaptions, selectedNotes);
		return {
			mode: 'full',
			captions: selectedCaptions,
			notes: selectedNotes,
			fromMs,
			toMs,
		};
	}

	const wm = sessionId ? watermarks[sessionId] : undefined;
	if (wm) {
		const deltaCaptions = sortLiveCaptions(
			ordered.filter((c) => c.id > wm.lastCaptionId),
		);
		const sentNotes = Math.max(0, wm.lastNoteCount ?? 0);
		const deltaNotes = notes.slice(sentNotes).filter((n) => !isCopilotNote(n));
		if (deltaCaptions.length === 0 && deltaNotes.length === 0) {
			return {
				mode: 'empty',
				captions: [],
				notes: [],
				fromMs: null,
				toMs: null,
			};
		}
		const { fromMs, toMs } = timeBounds(deltaCaptions, deltaNotes);
		return {
			mode: 'delta',
			captions: deltaCaptions,
			notes: deltaNotes,
			fromMs,
			toMs,
		};
	}

	const latestMs = ordered.reduce((max, c) => Math.max(max, c.endMs), 0);
	const cutoffMs = Math.max(0, latestMs - Math.max(0, recentWindowMs));
	const recentCaptions = sortLiveCaptions(
		ordered.filter((c) => c.endMs >= cutoffMs),
	);
	const selectedNotes = notes.filter((n) => !isCopilotNote(n));
	if (recentCaptions.length === 0 && selectedNotes.length === 0) {
		return { mode: 'empty', captions: [], notes: [], fromMs: null, toMs: null };
	}
	const { fromMs, toMs } = timeBounds(recentCaptions, selectedNotes);
	return {
		mode: 'recent',
		captions: recentCaptions,
		notes: selectedNotes,
		fromMs,
		toMs,
	};
};

export const buildChatPayload = (params: {
	sessionId: string;
	captions: LiveCaption[];
	notes?: OverlayNote[];
	watermarks: WatermarkMap;
	question: string;
	fullMeeting: boolean;
	recentWindowMs?: number;
}): ChatPayloadResult => {
	const question = params.question.trim();
	const notes = params.notes ?? [];
	const preview = selectContextCaptions(
		params.sessionId,
		params.captions,
		params.watermarks,
		params.fullMeeting,
		params.recentWindowMs,
		notes,
	);

	if (preview.captions.length === 0 && preview.notes.length === 0) {
		if (!question) {
			return {
				...preview,
				mode: 'empty',
				bodyMd: '',
				nextWatermark: null,
			};
		}
		return {
			...preview,
			mode: 'question-only',
			bodyMd: question,
			nextWatermark: null,
		};
	}

	const range = `${formatClock(preview.fromMs ?? 0)}..${formatClock(preview.toMs ?? 0)}`;
	const header =
		preview.mode === 'delta'
			? `[Live meeting continuation ${range}]`
			: preview.mode === 'full'
				? `[Live meeting transcript ${range}]`
				: `[Live meeting context ${range}]`;

	const blocks: string[] = [];
	if (preview.captions.length > 0) {
		blocks.push(
			`${header}\n${preview.captions.map(formatCaptionLine).join('\n')}`,
		);
	}
	if (preview.notes.length > 0) {
		const notesBlock = `**Notes:**\n${preview.notes.map(formatChatNoteLine).join('\n')}`;
		if (blocks.length === 0) {
			blocks.push(`${header}\n${notesBlock}`);
		} else {
			blocks.push(notesBlock);
		}
	}
	if (question) {
		blocks.push(question);
	}
	const bodyMd = blocks.join('\n\n');

	const wm = params.sessionId ? params.watermarks[params.sessionId] : undefined;
	const lastCaptionId = preview.captions.reduce(
		(max, c) => Math.max(max, c.id),
		wm?.lastCaptionId ?? 0,
	);
	const lastEndMs = preview.captions.reduce(
		(max, c) => Math.max(max, c.endMs),
		wm?.lastEndMs ?? 0,
	);
	const lastNoteCount = Math.max(wm?.lastNoteCount ?? 0, notes.length);

	return {
		...preview,
		bodyMd,
		nextWatermark: {
			lastCaptionId,
			lastEndMs,
			lastNoteCount,
		},
	};
};

export const formatBookmarkContext = (
	captions: LiveCaption[],
	nowMs: number,
	fallbackLabel: string,
	windowMs = DEFAULT_BOOKMARK_WINDOW_MS,
): string => {
	const cutoff = Math.max(0, nowMs - Math.max(0, windowMs));
	const recent = [...captions]
		.filter((c) => c.endMs >= cutoff && c.startMs <= nowMs + 2_000)
		.sort((a, b) => a.startMs - b.startMs);
	if (recent.length === 0) {
		return fallbackLabel;
	}
	const joined = recent
		.map((c) => `${speakerLabel(c.speaker)}: ${c.text.trim()}`)
		.join(' · ');
	if (joined.length <= MAX_BOOKMARK_CHARS) {
		return joined;
	}
	return `${joined.slice(0, MAX_BOOKMARK_CHARS - 1).trimEnd()}…`;
};
