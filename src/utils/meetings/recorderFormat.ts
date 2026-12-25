import type {
	InsightsActionItem,
	InsightsPromise,
	RecorderInsights,
	RecorderNote,
	RecorderSegment,
} from './recorderApi';
import { formatTimecode } from './transcriptParser';

export const SILENT_PEAK = 0.02;

export const transcriptToText = (
	segments: Pick<RecorderSegment, 'startMs' | 'speaker' | 'text'>[],
): string =>
	segments
		.map(
			(segment) =>
				`[${formatTimecode(segment.startMs)}] ${segment.speaker}: ${segment.text.replace(/\s+/g, ' ').trim()}`,
		)
		.join('\n');

const oneLine = (text: string): string => text.replace(/\s+/g, ' ').trim();

export const noteLine = (
	note: Pick<RecorderNote, 'tMs' | 'text' | 'tag'>,
): string =>
	`[${formatTimecode(note.tMs)}] Note${note.tag ? ` (${note.tag})` : ''}: ${oneLine(note.text)}`;

export type TranscriptEntry =
	| { kind: 'segment'; tMs: number; segment: RecorderSegment }
	| { kind: 'note'; tMs: number; note: RecorderNote };

export const mergeTimeline = (
	segments: RecorderSegment[],
	notes: RecorderNote[],
): TranscriptEntry[] => {
	const entries: TranscriptEntry[] = [
		...segments.map((segment) => ({
			kind: 'segment' as const,
			tMs: segment.startMs,
			segment,
		})),
		...notes.map((note) => ({ kind: 'note' as const, tMs: note.tMs, note })),
	];
	return entries
		.map((entry, index) => ({ entry, index }))
		.sort((a, b) => a.entry.tMs - b.entry.tMs || a.index - b.index)
		.map(({ entry }) => entry);
};

export interface ImportDraft {
	title: string;
	date: string;
	text: string;
}

const isoDate = (ms: number): string => {
	const d = new Date(ms);
	const pad = (n: number) => String(n).padStart(2, '0');
	return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

export const importDraft = (
	meta: { title: string; startedAt: number },
	segments: RecorderSegment[],
	notes: RecorderNote[],
): ImportDraft => ({
	title: meta.title,
	date: isoDate(meta.startedAt),
	text: mergeTimeline(segments, notes)
		.map((entry) =>
			entry.kind === 'segment'
				? transcriptToText([entry.segment])
				: noteLine(entry.note),
		)
		.join('\n'),
});

export const actionItemsDraft = (
	meta: { title: string; startedAt: number },
	items: InsightsActionItem[],
): ImportDraft => ({
	title: meta.title,
	date: isoDate(meta.startedAt),
	text: items
		.map(
			(item) =>
				`[${formatTimecode(item.startMs ?? 0)}] ${item.owner?.trim() || 'Unassigned'}: ${oneLine(item.text)}`,
		)
		.join('\n'),
});

export const promiseTaskTitle = (item: InsightsPromise): string => {
	const text = oneLine(item.text);
	const who = item.counterparty?.trim();
	if (item.direction === 'received') {
		return `[Waiting] ${who ? `${who}: ` : ''}${text}`;
	}
	return `[Promise] ${text}${who ? ` (${who})` : ''}`;
};

export const promiseTaskDescription = (
	item: InsightsPromise,
	meetingTitle: string,
): string => {
	const lines: string[] = [];
	const who = item.counterparty?.trim();
	if (who) {
		lines.push(
			item.direction === 'received'
				? `Promised by: ${who}`
				: `Promised to: ${who}`,
		);
	}
	const due = item.dueHint?.trim();
	if (due) lines.push(`Due: ${due}`);
	const at = item.startMs === null ? '' : ` at ${formatTimecode(item.startMs)}`;
	lines.push(`Source: meeting "${meetingTitle}"${at}`);
	return lines.join('\n');
};

export const promiseDraft = (
	meta: { title: string; startedAt: number },
	item: InsightsPromise,
): ImportDraft => ({
	title: meta.title,
	date: isoDate(meta.startedAt),
	text: `[${formatTimecode(item.startMs ?? 0)}] ${promiseTaskTitle(item)}`,
});

export const insightsToText = (insights: RecorderInsights): string => {
	const blocks = [`Summary\n${insights.summary.trim()}`];
	const list = (title: string, lines: string[]) => {
		if (lines.length)
			blocks.push(`${title}\n${lines.map((l) => `- ${l}`).join('\n')}`);
	};
	list('Decisions', insights.decisions.map(oneLine));
	list(
		'Action items',
		insights.actionItems.map(
			(item) =>
				`${item.startMs === null ? '' : `[${formatTimecode(item.startMs)}] `}${item.owner ? `${item.owner}: ` : ''}${oneLine(item.text)}`,
		),
	);
	list(
		'Promises',
		(insights.promises ?? []).map((item) => {
			const prefix = item.direction === 'received' ? 'Received' : 'Made';
			const at =
				item.startMs === null ? '' : `[${formatTimecode(item.startMs)}] `;
			const who = item.counterparty ? ` (${item.counterparty})` : '';
			const due = item.dueHint ? ` — ${item.dueHint}` : '';
			return `${at}${prefix}${who}: ${oneLine(item.text)}${due}`;
		}),
	);
	list('Open questions', insights.openQuestions.map(oneLine));
	list(
		'Notes',
		insights.noteSections.map(
			(section) =>
				`[${formatTimecode(section.tMs)}] ${section.tag}: ${oneLine(section.text)}`,
		),
	);
	return blocks.join('\n\n');
};

export const formatDuration = (ms: number): string => formatTimecode(ms);

export const formatMeetingTimeRange = (
	startedAt: number,
	endedAt?: number | null,
	locale?: string,
): string => {
	const start = new Date(startedAt);
	const dateFmt = new Intl.DateTimeFormat(locale, {
		year: 'numeric',
		month: 'short',
		day: 'numeric',
	});
	const timeFmt = new Intl.DateTimeFormat(locale, {
		hour: '2-digit',
		minute: '2-digit',
		hourCycle: 'h23',
	});
	const startDate = dateFmt.format(start);
	const startTime = timeFmt.format(start);
	if (endedAt == null || !Number.isFinite(endedAt) || endedAt < startedAt) {
		return `${startDate}, ${startTime}`;
	}
	const end = new Date(endedAt);
	const sameDay =
		start.getFullYear() === end.getFullYear() &&
		start.getMonth() === end.getMonth() &&
		start.getDate() === end.getDate();
	const endTime = timeFmt.format(end);
	if (sameDay) {
		return `${startDate}, ${startTime}–${endTime}`;
	}
	return `${startDate}, ${startTime} – ${dateFmt.format(end)}, ${endTime}`;
};

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];

export const formatBytes = (bytes: number): string => {
	if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
	let value = bytes;
	let unit = 0;
	while (value >= 1024 && unit < UNITS.length - 1) {
		value /= 1024;
		unit += 1;
	}
	const digits = unit > 0 && value < 10 ? 1 : 0;
	return `${value.toFixed(digits)} ${UNITS[unit]}`;
};

export const peakStatus = (peak: number): 'ok' | 'silent' =>
	peak >= SILENT_PEAK ? 'ok' : 'silent';

export const copyToClipboard = async (text: string): Promise<boolean> => {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		return false;
	}
};

export const errorMessage = (caught: unknown): string => {
	if (typeof caught === 'string') return caught;
	if (caught instanceof Error) return caught.message;
	return String(caught);
};

const MODEL_BADGES: Record<string, string> = {
	gigaam: 'GigaAM v4',
	turbo: 'Whisper turbo',
	medium: 'Whisper medium',
	small: 'Whisper small',
	base: 'Whisper base',
	tiny: 'Whisper tiny',
};

export const formatModelBadge = (
	code: string | null | undefined,
	externalLabel = 'External STT',
): string | null => {
	const trimmed = code?.trim();
	if (!trimmed) return null;
	if (trimmed === 'external') return externalLabel;
	return MODEL_BADGES[trimmed] ?? trimmed;
};
