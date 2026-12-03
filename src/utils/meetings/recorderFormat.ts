import type { RecorderSegment } from './recorderApi';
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

export const formatDuration = (ms: number): string => formatTimecode(ms);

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
