import { formatClock, type LiveCaption } from './overlayState';

export const DEFAULT_RECENT_WINDOW_MS = 180_000;
export const DEFAULT_BOOKMARK_WINDOW_MS = 20_000;
const MAX_BOOKMARK_CHARS = 360;

export interface SessionWatermark {
	lastCaptionId: number;
	lastEndMs: number;
}

export type WatermarkMap = Record<string, SessionWatermark>;

export type ChatContextMode =
	'delta' | 'recent' | 'full' | 'question-only' | 'empty';

export interface ChatPayloadPreview {
	mode: ChatContextMode;
	captions: LiveCaption[];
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

export const selectContextCaptions = (
	sessionId: string,
	captions: LiveCaption[],
	watermarks: WatermarkMap,
	fullMeeting: boolean,
	recentWindowMs = DEFAULT_RECENT_WINDOW_MS,
): ChatPayloadPreview => {
	const ordered = [...captions].sort((a, b) => a.id - b.id);
	if (ordered.length === 0) {
		return { mode: 'empty', captions: [], fromMs: null, toMs: null };
	}

	if (fullMeeting) {
		return {
			mode: 'full',
			captions: ordered,
			fromMs: ordered[0].startMs,
			toMs: ordered[ordered.length - 1].endMs,
		};
	}

	const wm = sessionId ? watermarks[sessionId] : undefined;
	if (wm) {
		const delta = ordered.filter((c) => c.id > wm.lastCaptionId);
		if (delta.length === 0) {
			return { mode: 'empty', captions: [], fromMs: null, toMs: null };
		}
		return {
			mode: 'delta',
			captions: delta,
			fromMs: delta[0].startMs,
			toMs: delta[delta.length - 1].endMs,
		};
	}

	const latestMs = ordered[ordered.length - 1].endMs;
	const cutoffMs = Math.max(0, latestMs - Math.max(0, recentWindowMs));
	const recent = ordered.filter((c) => c.endMs >= cutoffMs);
	if (recent.length === 0) {
		return { mode: 'empty', captions: [], fromMs: null, toMs: null };
	}
	return {
		mode: 'recent',
		captions: recent,
		fromMs: recent[0].startMs,
		toMs: recent[recent.length - 1].endMs,
	};
};

export const buildChatPayload = (params: {
	sessionId: string;
	captions: LiveCaption[];
	watermarks: WatermarkMap;
	question: string;
	fullMeeting: boolean;
	recentWindowMs?: number;
}): ChatPayloadResult => {
	const question = params.question.trim();
	const preview = selectContextCaptions(
		params.sessionId,
		params.captions,
		params.watermarks,
		params.fullMeeting,
		params.recentWindowMs,
	);

	if (preview.captions.length === 0) {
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
	const transcript = preview.captions.map(formatCaptionLine).join('\n');
	const bodyMd = question
		? `${header}\n${transcript}\n\n${question}`
		: `${header}\n${transcript}`;
	const last = preview.captions[preview.captions.length - 1];

	return {
		...preview,
		bodyMd,
		nextWatermark: {
			lastCaptionId: last.id,
			lastEndMs: last.endMs,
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
