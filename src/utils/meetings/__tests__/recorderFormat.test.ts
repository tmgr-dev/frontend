import {
	actionItemsDraft,
	errorMessage,
	formatBytes,
	formatDuration,
	formatMeetingTimeRange,
	importDraft,
	insightsToText,
	mergeTimeline,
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

describe('formatMeetingTimeRange', () => {
	it('formats same-day start and end times with an en-dash', () => {
		const start = new Date(2026, 11, 25, 11, 4).getTime();
		const end = new Date(2026, 11, 25, 11, 23).getTime();
		expect(formatMeetingTimeRange(start, end, 'en-US')).toBe(
			'Dec 25, 2026, 11:04–11:23',
		);
	});

	it('formats cross-day ranges with both dates', () => {
		const start = new Date(2026, 11, 25, 23, 50).getTime();
		const end = new Date(2026, 11, 26, 0, 15).getTime();
		expect(formatMeetingTimeRange(start, end, 'en-US')).toBe(
			'Dec 25, 2026, 23:50 – Dec 26, 2026, 00:15',
		);
	});

	it('falls back to start time when endedAt is missing or invalid', () => {
		const start = new Date(2026, 11, 25, 11, 4).getTime();
		expect(formatMeetingTimeRange(start, null, 'en-US')).toBe(
			'Dec 25, 2026, 11:04',
		);
		expect(formatMeetingTimeRange(start, undefined, 'en-US')).toBe(
			'Dec 25, 2026, 11:04',
		);
		expect(formatMeetingTimeRange(start, start - 1000, 'en-US')).toBe(
			'Dec 25, 2026, 11:04',
		);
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

describe('notes and import drafts', () => {
	const segments = [
		{ startMs: 5_000, endMs: 9_000, speaker: 'You' as const, text: 'Start' },
		{
			startMs: 3_723_000,
			endMs: 3_730_000,
			speaker: 'Others' as const,
			text: 'Late',
		},
	];
	const notes = [
		{ tMs: 5_000, text: 'Check\nthe budget', tag: 'task' },
		{ tMs: 60_000, text: 'Plain note', tag: null },
	];

	it('places notes between segments by timecode and keeps segments first on ties', () => {
		const order = mergeTimeline(segments, notes).map((entry) => entry.kind);

		expect(order).toEqual(['segment', 'note', 'note', 'segment']);
	});

	it('builds the import text from segments and notes with hour timecodes', () => {
		const draft = importDraft(
			{ title: 'Standup', startedAt: new Date(2026, 11, 6, 10).getTime() },
			segments,
			notes,
		);

		expect(draft.title).toBe('Standup');
		expect(draft.date).toBe('2026-12-06');
		expect(draft.text).toBe(
			[
				'[00:05] You: Start',
				'[00:05] Note (task): Check the budget',
				'[01:00] Note: Plain note',
				'[1:02:03] Others: Late',
			].join('\n'),
		);
	});

	it('round-trips through the transcript parser', () => {
		const draft = importDraft({ title: 't', startedAt: 0 }, segments, notes);

		expect(parseTranscript(draft.text).segments).toHaveLength(4);
	});

	it('writes action items as timecoded owner lines', () => {
		const draft = actionItemsDraft({ title: 'Standup', startedAt: 0 }, [
			{ text: 'Send the deck', owner: 'Ana', startMs: 65_000 },
			{ text: 'Book a room', owner: null, startMs: null },
		]);

		expect(draft.text).toBe(
			'[01:05] Ana: Send the deck\n[00:00] Unassigned: Book a room',
		);
	});

	it('renders insights as plain text sections', () => {
		const text = insightsToText({
			generatedAt: 0,
			model: 'm',
			source: 'local',
			remoteHost: null,
			language: 'en',
			summary: 'We met.',
			decisions: ['Ship it'],
			actionItems: [{ text: 'Do it', owner: 'Ana', startMs: 1_000 }],
			openQuestions: [],
			noteSections: [],
		});

		expect(text).toBe(
			'Summary\nWe met.\n\nDecisions\n- Ship it\n\nAction items\n- [00:01] Ana: Do it',
		);
	});
});
