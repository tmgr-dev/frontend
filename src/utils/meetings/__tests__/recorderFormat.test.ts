import {
	errorMessage,
	formatBytes,
	formatDuration,
	peakStatus,
	transcriptToText,
} from '../recorderFormat';
import { parseTranscript } from '../transcriptParser';

describe('transcriptToText', () => {
	it('writes one timecoded line per segment with the speaker', () => {
		const text = transcriptToText([
			{ startMs: 5_000, speaker: 'You', text: 'Let us start' },
			{ startMs: 754_000, speaker: 'Others', text: 'Agreed' },
			{ startMs: 3_723_000, speaker: 'Others', text: 'Late note' },
		]);

		expect(text).toBe(
			[
				'[00:05] You: Let us start',
				'[12:34] Others: Agreed',
				'[1:02:03] Others: Late note',
			].join('\n'),
		);
	});

	it('collapses line breaks so each segment stays on one line', () => {
		expect(
			transcriptToText([
				{ startMs: 0, speaker: 'You', text: 'first\n  second ' },
			]),
		).toBe('[00:00] You: first second');
	});

	it('produces text that parseTranscript reads back', () => {
		const text = transcriptToText([
			{ startMs: 5_000, speaker: 'You', text: 'Let us start' },
			{ startMs: 754_000, speaker: 'Others', text: 'Agreed: ship it' },
		]);

		expect(parseTranscript(text).segments).toEqual([
			{ startMs: 5_000, speaker: 'You', text: 'Let us start' },
			{ startMs: 754_000, speaker: 'Others', text: 'Agreed: ship it' },
		]);
	});

	it('returns an empty string for no segments', () => {
		expect(transcriptToText([])).toBe('');
	});
});

describe('formatDuration', () => {
	it('shows mm:ss and h:mm:ss', () => {
		expect(formatDuration(0)).toBe('00:00');
		expect(formatDuration(754_000)).toBe('12:34');
		expect(formatDuration(3_723_000)).toBe('1:02:03');
	});
});

describe('formatBytes', () => {
	it('scales through units', () => {
		expect(formatBytes(0)).toBe('0 B');
		expect(formatBytes(-5)).toBe('0 B');
		expect(formatBytes(Number.NaN)).toBe('0 B');
		expect(formatBytes(512)).toBe('512 B');
		expect(formatBytes(2048)).toBe('2.0 KB');
		expect(formatBytes(15 * 1024 * 1024)).toBe('15 MB');
		expect(formatBytes(3.5 * 1024 ** 3)).toBe('3.5 GB');
	});
});

describe('peakStatus', () => {
	it('marks peaks below the threshold as silent', () => {
		expect(peakStatus(0)).toBe('silent');
		expect(peakStatus(0.019)).toBe('silent');
		expect(peakStatus(0.02)).toBe('ok');
		expect(peakStatus(0.7)).toBe('ok');
	});
});

describe('errorMessage', () => {
	it('reads strings, Errors and other values', () => {
		expect(errorMessage('model missing')).toBe('model missing');
		expect(errorMessage(new Error('disk full'))).toBe('disk full');
		expect(errorMessage(42)).toBe('42');
	});
});
