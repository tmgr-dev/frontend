import {
	buildChatPayload,
	COPILOT_NOTE_TAG,
	formatBookmarkContext,
	formatCopilotNoteText,
	selectContextCaptions,
	type WatermarkMap,
} from '../chatCopilot';
import {
	formatNoteLine,
	NOTE_CHIPS,
	noteTagIcon,
	type LiveCaption,
	type OverlayNote,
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
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 4,
			lastEndMs: 376_000,
			lastNoteCount: 0,
		});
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
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 4,
			lastEndMs: 376_000,
			lastNoteCount: 0,
		});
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

describe('chatCopilot meeting notes watermark', () => {
	const captions: LiveCaption[] = [
		cap(1, 10_000, 14_000, 'you', 'Opening agenda'),
		cap(2, 200_000, 204_000, 'others', 'Cache invalidation is flaky'),
		cap(3, 350_000, 355_000, 'you', 'Let us check R2DBC pool'),
	];
	const notes: OverlayNote[] = [
		{ tMs: 12_000, text: 'Confirm Q3 launch date', tag: 'decision' },
		{ tMs: 210_000, text: 'Check cache TTL', tag: 'task' },
		{ tMs: 352_000, text: 'Marked moment', tag: null },
	];

	it('includes all meeting notes and recent captions on first send to a session', () => {
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			notes,
			watermarks: {},
			question: 'What did we decide?',
			fullMeeting: false,
		});
		expect(res.mode).toBe('recent');
		expect(res.captions.map((c) => c.id)).toEqual([2, 3]);
		expect(res.notes).toHaveLength(3);
		expect(res.bodyMd).toContain('**Notes:**');
		expect(res.bodyMd).toContain('- [00:12] [decision] Confirm Q3 launch date');
		expect(res.bodyMd).toContain('- [03:30] [task] Check cache TTL');
		expect(res.bodyMd).toContain('- [05:52] Marked moment');
		expect(res.bodyMd).toContain('What did we decide?');
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 3,
			lastEndMs: 355_000,
			lastNoteCount: 3,
		});
	});

	it('sends only newly added notes on second send to the same session without duplicates', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': {
				lastCaptionId: 3,
				lastEndMs: 355_000,
				lastNoteCount: 2,
			},
		};
		const nextCaptions = [
			...captions,
			cap(4, 370_000, 375_000, 'others', 'Will test today'),
		];
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions: nextCaptions,
			notes,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(res.mode).toBe('delta');
		expect(res.captions.map((c) => c.id)).toEqual([4]);
		expect(res.notes).toEqual([notes[2]]);
		expect(res.bodyMd).not.toContain('Confirm Q3 launch date');
		expect(res.bodyMd).not.toContain('Check cache TTL');
		expect(res.bodyMd).toContain('**Notes:**\n- [05:52] Marked moment');
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 4,
			lastEndMs: 375_000,
			lastNoteCount: 3,
		});
	});

	it('sends when only new notes exist with 0 new captions and empty question, advancing watermark', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': {
				lastCaptionId: 3,
				lastEndMs: 355_000,
				lastNoteCount: 2,
			},
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			notes,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(res.mode).toBe('delta');
		expect(res.captions).toEqual([]);
		expect(res.notes).toEqual([notes[2]]);
		expect(res.bodyMd).toBe(
			'[Live meeting continuation 05:52..05:52]\n**Notes:**\n- [05:52] Marked moment',
		);
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 3,
			lastEndMs: 355_000,
			lastNoteCount: 3,
		});
	});

	it('allows notes-only first send when no captions exist yet and sends later captions on next send', () => {
		const first = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions: [],
			notes: [notes[0]],
			watermarks: {},
			question: '',
			fullMeeting: false,
		});
		expect(first.mode).toBe('recent');
		expect(first.captions).toEqual([]);
		expect(first.notes).toEqual([notes[0]]);
		expect(first.bodyMd).toBe(
			'[Live meeting context 00:12..00:12]\n**Notes:**\n- [00:12] [decision] Confirm Q3 launch date',
		);
		expect(first.nextWatermark).toEqual({
			lastCaptionId: 0,
			lastEndMs: 0,
			lastNoteCount: 1,
		});

		const second = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions: [captions[0]],
			notes: [notes[0]],
			watermarks: { 'session:mac:s1': first.nextWatermark! },
			question: '',
			fullMeeting: false,
		});
		expect(second.mode).toBe('delta');
		expect(second.captions.map((c) => c.id)).toEqual([1]);
		expect(second.notes).toEqual([]);
		expect(second.bodyMd).not.toContain('**Notes:**');
		expect(second.nextWatermark).toEqual({
			lastCaptionId: 1,
			lastEndMs: 14_000,
			lastNoteCount: 1,
		});
	});

	it('includes all notes when switching to a different session', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': {
				lastCaptionId: 3,
				lastEndMs: 355_000,
				lastNoteCount: 3,
			},
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s2',
			captions,
			notes,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(res.mode).toBe('recent');
		expect(res.notes).toHaveLength(3);
		expect(res.bodyMd).toContain('- [00:12] [decision] Confirm Q3 launch date');
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 3,
			lastEndMs: 355_000,
			lastNoteCount: 3,
		});
	});

	it('includes all captions and all notes when fullMeeting is enabled', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': {
				lastCaptionId: 3,
				lastEndMs: 355_000,
				lastNoteCount: 3,
			},
		};
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			notes,
			watermarks,
			question: '',
			fullMeeting: true,
		});
		expect(res.mode).toBe('full');
		expect(res.captions.map((c) => c.id)).toEqual([1, 2, 3]);
		expect(res.notes).toHaveLength(3);
		expect(res.bodyMd).toContain('[Live meeting transcript 00:10..05:55]');
		expect(res.bodyMd).toContain('[00:10] You: Opening agenda');
		expect(res.bodyMd).toContain('- [00:12] [decision] Confirm Q3 launch date');
		expect(res.bodyMd).toContain('- [03:30] [task] Check cache TTL');
		expect(res.bodyMd).toContain('- [05:52] Marked moment');
	});

	it('does not echo copilot notes back to any session and still advances watermark', () => {
		const watermarks: WatermarkMap = {
			'session:mac:s1': {
				lastCaptionId: 3,
				lastEndMs: 355_000,
				lastNoteCount: 1,
			},
		};
		const withReply: OverlayNote[] = [
			notes[0],
			{
				tMs: 360_000,
				text: '[ADVERTISERS] Ticket ADV-12 is in review',
				tag: COPILOT_NOTE_TAG,
			},
		];
		const noNewUserNotes = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			notes: withReply,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(noNewUserNotes.mode).toBe('empty');
		expect(noNewUserNotes.notes).toEqual([]);

		const withFollowupUserNote = [...withReply, notes[1]];
		const delta = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions,
			notes: withFollowupUserNote,
			watermarks,
			question: '',
			fullMeeting: false,
		});
		expect(delta.mode).toBe('delta');
		expect(delta.notes).toEqual([notes[1]]);
		expect(delta.bodyMd).not.toContain('ADV-12');
		expect(delta.nextWatermark).toEqual({
			lastCaptionId: 3,
			lastEndMs: 355_000,
			lastNoteCount: 3,
		});

		const otherSession = buildChatPayload({
			sessionId: 'session:mac:s2',
			captions,
			notes: withFollowupUserNote,
			watermarks: {},
			question: '',
			fullMeeting: false,
		});
		expect(otherSession.notes).toEqual([notes[0], notes[1]]);
		expect(otherSession.bodyMd).not.toContain('ADV-12');
	});

	it('renders out-of-order captions chronologically in bodyMd while tracking max caption id', () => {
		const outOfOrder: LiveCaption[] = [
			cap(1, 2_000, 4_000, 'others', 'Second'),
			cap(2, 0, 2_000, 'you', 'First'),
		];
		const res = buildChatPayload({
			sessionId: 'session:mac:s1',
			captions: outOfOrder,
			watermarks: {},
			question: '',
			fullMeeting: false,
		});
		expect(res.captions.map((c) => c.id)).toEqual([2, 1]);
		expect(res.bodyMd).toBe(
			'[Live meeting context 00:00..00:04]\n[00:00] You: First\n[00:02] Others: Second',
		);
		expect(res.nextWatermark).toEqual({
			lastCaptionId: 2,
			lastEndMs: 4_000,
			lastNoteCount: 0,
		});
	});

	it('formats and bounds copilot note text cleanly', () => {
		expect(
			formatCopilotNoteText('ADVERTISERS', '  Line 1\r\n\r\n\r\nLine 2  '),
		).toBe('[ADVERTISERS] Line 1\n\nLine 2');
		expect(formatCopilotNoteText('Bot', '   ')).toBe('');
		const bounded = formatCopilotNoteText('Bot', 'a'.repeat(100), 20);
		expect(bounded.length).toBeLessThanOrEqual(20);
		expect(bounded.endsWith('…')).toBe(true);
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
		expect(noteTagIcon('copilot')).toBe('✨');
		expect(noteTagIcon(null)).toBe('🔖');
		expect(
			formatNoteLine({ tMs: 48_000, text: 'Fix cache', tag: 'task' }),
		).toBe('[00:48] ✅ Fix cache');
		expect(
			formatNoteLine({ tMs: 192_000, text: 'Explain R2DBC', tag: 'clarify' }),
		).toBe('[03:12] ❓ Explain R2DBC');
	});
});
