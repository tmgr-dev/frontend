import {
	buildChatPayload,
	formatBookmarkContext,
	selectContextCaptions,
	type WatermarkMap,
} from '../chatCopilot';
import {
	formatNoteLine,
	NOTE_CHIPS,
	noteTagIcon,
	type LiveCaption,
} from '../overlayState';

const cap = (
	id: number,
	startMs: number,
	endMs: number,
	speaker: 'you' | 'others',
	text: string,
): LiveCaption => ({
	id,
	recordingId: 'rec-1',
	startMs,
	endMs,
	speaker,
	text,
});

describe('chatCopilot delta watermark', () => {
	const captions: LiveCaption[] = [
		cap(1, 10_000, 14_000, 'you', 'Opening agenda'),
		cap(2, 200_000, 204_000, 'others', 'Cache invalidation is flaky'),
		cap(3, 350_000, 355_000, 'you', 'Let us check R2DBC pool'),
		cap(4, 370_000, 376_000, 'others', 'Sounds good'),
	];

	it('sends recent 3-minute window for a new session and advances watermark', () => {
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			watermarks: {},
			question: 'Any red flags?',
			fullMeeting: false,
		});
		expect(res.mode).toBe('recent');
		expect(res.captions.map((c) => c.id)).toEqual([2, 3, 4]);
		expect(res.bodyMd).toContain('[Live meeting context 03:20..06:16]');
		expect(res.bodyMd).toContain('[03:20] Others: Cache invalidation is flaky');
		expect(res.bodyMd).toContain('[05:50] You: Let us check R2DBC pool');
		expect(res.bodyMd).toContain('Any red flags?');
		expect(res.nextWatermark).toEqual({ lastCaptionId: 4, lastEndMs: 376_000 });
	});

	it('sends only new delta on subsequent sends to the same session', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 2, lastEndMs: 204_000 },
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(res.mode).toBe('delta');
		expect(res.captions.map((c) => c.id)).toEqual([3, 4]);
		expect(res.bodyMd).toBe(
			'[Live meeting continuation 05:50..06:16]\n' +
				'[05:50] You: Let us check R2DBC pool\n' +
				'[06:10] Others: Sounds good',
		);
		expect(res.nextWatermark).toEqual({ lastCaptionId: 4, lastEndMs: 376_000 });
	});

	it('returns empty when same session is up to date and no question is typed', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 4, lastEndMs: 376_000 },
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			watermarks,
			question: '   ',
			fullMeeting: false,
		});
		expect(res.mode).toBe('empty');
		expect(res.bodyMd).toBe('');
		expect(res.nextWatermark).toBeNull();
	});

	it('sends question-only when same session is up to date but question is provided', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 4, lastEndMs: 376_000 },
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			watermarks,
			question: 'Summarize action items',
			fullMeeting: false,
		});
		expect(res.mode).toBe('question-only');
		expect(res.bodyMd).toBe('Summarize action items');
		expect(res.nextWatermark).toBeNull();
	});

	it('switches independently to a new session with recent 3m window', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 4, lastEndMs: 376_000 },
		};
		const preview = selectContextCaptions(
			'session:mac:s2',
			captions,
			watermarks,
			false,
		);
		expect(preview.mode).toBe('recent');
		expect(preview.captions.map((c) => c.id)).toEqual([2, 3, 4]);
	});

	it('does not resend captions with lower id even when endMs is later across channels', () => {
		const mixed: LiveCaption[] = [
			cap(1, 10_000, 18_000, 'others', 'Longer system utterance'),
			cap(2, 11_000, 14_000, 'you', 'Short reply'),
			cap(3, 19_000, 22_000, 'you', 'Next point'),
		];
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 2, lastEndMs: 14_000 },
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions: mixed,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(res.mode).toBe('delta');
		expect(res.captions.map((c) => c.id)).toEqual([3]);
	});

	it('sends full meeting transcript when fullMeeting toggle is enabled', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': { lastCaptionId: 3, lastEndMs: 355_000 },
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			watermarks,
			question: '',
			fullMeeting: true,
		});
		expect(res.mode).toBe('full');
		expect(res.captions.map((c) => c.id)).toEqual([1, 2, 3, 4]);
		expect(res.bodyMd).toContain('[Live meeting transcript 00:10..06:16]');
		expect(res.bodyMd).toContain('[00:10] You: Opening agenda');
	});
});

describe('bookmark context & note chip formatting', () => {
	it('attaches recent 20s of live captions to a 1-click bookmark', () => {
		const captions: LiveCaption[] = [
			cap(1, 5_000, 9_000, 'you', 'Old topic'),
			cap(2, 42_000, 46_000, 'others', 'Need to fix cache TTL'),
			cap(3, 52_000, 56_000, 'you', 'Agreed, 5 minutes'),
		];
		expect(formatBookmarkContext(captions, 58_000, 'Marked moment')).toBe(
			'Others: Need to fix cache TTL · You: Agreed, 5 minutes',
		);
		expect(formatBookmarkContext([], 58_000, 'Marked moment')).toBe(
			'Marked moment',
		);
	});

	it('maps all 4 clear note chips and formats note timeline lines', () => {
		expect(NOTE_CHIPS.map((c) => c.tag)).toEqual([
			'task',
			'decision',
			'clarify',
			'dig',
		]);
		expect(noteTagIcon('task')).toBe('✅');
		expect(noteTagIcon('decision')).toBe('⚡');
		expect(noteTagIcon('clarify')).toBe('❓');
		expect(noteTagIcon('dig')).toBe('🔍');
		expect(noteTagIcon(null)).toBe('🔖');
		expect(
			formatNoteLine({ tMs: 48_000, text: 'Fix cache', tag: 'task' }),
		).toBe('[00:48] ✅ Fix cache');
		expect(
			formatNoteLine({ tMs: 192_000, text: 'Explain R2DBC', tag: 'clarify' }),
		).toBe('[03:12] ❓ Explain R2DBC');
	});
});
