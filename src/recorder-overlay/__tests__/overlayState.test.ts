import {
	copyText,
	formatClock,
	initialState,
	percentOf,
	reduce,
	sortLiveCaptions,
	toggleTag,
	type LiveCaption,
	type OverlayState,
	type StatusPoll,
} from '../overlayState';

const recording: StatusPoll = {
	state: 'recording',
	recordingId: 'r1',
	elapsedMs: 65_000,
	micLevel: 0.4,
	systemLevel: 0.7,
	muted: false,
};

const progress = (phase: any, doneMs = 0, totalMs = 0, error?: string) => ({
	type: 'progress' as const,
	progress: { id: 'r1', phase, doneMs, totalMs, error },
});

describe('overlay state machine', () => {
	it('starts idle and stays idle on idle polls', () => {
		const next = reduce(initialState, {
			type: 'status',
			status: { ...recording, state: 'idle', recordingId: null },
		});
		expect(next).toBe(initialState);
	});

	it('moves to recording from a status poll and keeps levels clamped', () => {
		const next = reduce(initialState, {
			type: 'status',
			status: { ...recording, micLevel: 3, systemLevel: -1 },
		});
		expect(next).toMatchObject({
			kind: 'recording',
			recordingId: 'r1',
			elapsedMs: 65_000,
			micLevel: 1,
			systemLevel: 0,
		});
	});

	it('flattens the You meter while muted', () => {
		const next = reduce(initialState, {
			type: 'status',
			status: { ...recording, muted: true },
		});
		expect(next).toMatchObject({ muted: true, micLevel: 0, systemLevel: 0.7 });
	});

	it('goes to done without a transcript when recording ends and nothing transcribes', () => {
		const rec = reduce(initialState, { type: 'status', status: recording });
		const next = reduce(rec, {
			type: 'status',
			status: { ...recording, state: 'idle', recordingId: null },
		});
		expect(next).toMatchObject({
			kind: 'done',
			recordingId: 'r1',
			hasTranscript: false,
		});
	});

	it('shows transcribing with percent from progress events', () => {
		const rec = reduce(initialState, { type: 'status', status: recording });
		const stopped = reduce(rec, {
			type: 'stopped',
			id: 'r1',
			transcribing: true,
		});
		expect(stopped.kind).toBe('transcribing');
		const next = reduce(stopped, progress('transcribing', 42, 100));
		expect(next).toMatchObject({ kind: 'transcribing', percent: 42 });
	});

	it('keeps the percent across status polls of the same job', () => {
		const t = reduce(initialState, progress('transcribing', 50, 100));
		const next = reduce(t, {
			type: 'status',
			status: { ...recording, state: 'transcribing' },
		});
		expect(next.percent).toBe(50);
	});

	it('finishes with a transcript on the done phase', () => {
		const t = reduce(initialState, progress('transcribing', 10, 100));
		expect(reduce(t, progress('done', 100, 100))).toMatchObject({
			kind: 'done',
			recordingId: 'r1',
			hasTranscript: true,
		});
	});

	it('reports failures with the message and falls back to a default', () => {
		expect(
			reduce(initialState, progress('failed', 0, 0, 'no model')),
		).toMatchObject({
			kind: 'error',
			message: 'no model',
		});
		expect(reduce(initialState, progress('failed')).message).toBe(
			'Transcription failed',
		);
	});

	it('returns to idle on cancel and on dismiss', () => {
		const t = reduce(initialState, progress('transcribing', 10, 100));
		expect(reduce(t, progress('cancelled'))).toEqual(initialState);
		const err = reduce(initialState, progress('failed'));
		expect(reduce(err, { type: 'dismiss' })).toEqual(initialState);
	});

	it('ignores job progress while recording', () => {
		const rec = reduce(initialState, { type: 'status', status: recording });
		expect(reduce(rec, progress('done'))).toBe(rec);
	});

	it('treats an idle poll during transcribing as finished', () => {
		const t: OverlayState = {
			...initialState,
			kind: 'transcribing',
			recordingId: 'r1',
		};
		const next = reduce(t, {
			type: 'status',
			status: { ...recording, state: 'idle', recordingId: null },
		});
		expect(next).toMatchObject({ kind: 'done', hasTranscript: true });
	});

	it('stopped without a model goes straight to done', () => {
		expect(
			reduce(initialState, { type: 'stopped', id: 'r2', transcribing: false }),
		).toMatchObject({
			kind: 'done',
			recordingId: 'r2',
			hasTranscript: false,
		});
	});
});

describe('helpers', () => {
	it('computes percents safely', () => {
		expect(percentOf(1, 3)).toBe(33);
		expect(percentOf(5, 0)).toBe(0);
		expect(percentOf(200, 100)).toBe(100);
	});

	it('formats clocks', () => {
		expect(formatClock(0)).toBe('00:00');
		expect(formatClock(65_000)).toBe('01:05');
		expect(formatClock(3_725_000)).toBe('1:02:05');
	});

	it('formats the copied transcript in time order', () => {
		expect(
			copyText([
				{ startMs: 70_000, speaker: 'Others', text: ' Hi ' },
				{ startMs: 5_000, speaker: 'You', text: 'Hello' },
			]),
		).toBe('[00:05] You: Hello\n[01:10] Others: Hi');
	});

	it('toggles a tag on and off', () => {
		expect(toggleTag(null, 'task')).toBe('task');
		expect(toggleTag('task', 'task')).toBeNull();
		expect(toggleTag('task', 'dig')).toBe('dig');
	});

	it('orders live captions chronologically by startMs and tie-breaks by id', () => {
		const input: LiveCaption[] = [
			{
				id: 1,
				recordingId: 'r1',
				startMs: 2_000,
				endMs: 4_000,
				speaker: 'others',
				text: 'Second',
			},
			{
				id: 3,
				recordingId: 'r1',
				startMs: 0,
				endMs: 2_000,
				speaker: 'you',
				text: 'First tie later id',
			},
			{
				id: 2,
				recordingId: 'r1',
				startMs: 0,
				endMs: 1_500,
				speaker: 'you',
				text: 'First tie earlier id',
			},
		];
		expect(sortLiveCaptions(input).map((c) => c.id)).toEqual([2, 3, 1]);
	});
});
