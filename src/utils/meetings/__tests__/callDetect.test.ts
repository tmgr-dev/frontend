import enMeetings from '@/locales/en/meetings.json';
import ruMeetings from '@/locales/ru/meetings.json';
import {
	buildCallDetectedToast,
	CALL_SNOOZE_MS,
	createCallSnoozeTracker,
} from '../callDetect';
import {
	insightsToText,
	promiseDraft,
	promiseTaskDescription,
	promiseTaskTitle,
} from '../recorderFormat';

describe('callDetect', () => {
	it('snoozes dismissed calls for 30 minutes without blocking other calls', () => {
		const tracker = createCallSnoozeTracker();
		const t0 = 1_000_000;

		expect(tracker.isSnoozed('browser:meet.google.com', t0)).toBe(false);
		tracker.snooze('browser:meet.google.com', t0);
		expect(tracker.isSnoozed('browser:meet.google.com', t0 + 1000)).toBe(true);
		expect(tracker.isSnoozed('app:zoom', t0 + 1000)).toBe(false);
		expect(
			tracker.isSnoozed('browser:meet.google.com', t0 + CALL_SNOOZE_MS - 1),
		).toBe(true);
		expect(
			tracker.isSnoozed('browser:meet.google.com', t0 + CALL_SNOOZE_MS),
		).toBe(false);
	});

	it('ignores empty call ids and supports clear', () => {
		const tracker = createCallSnoozeTracker();
		tracker.snooze('   ', 100);
		expect(tracker.isSnoozed('', 100)).toBe(false);
		tracker.snooze('app:slack', 100);
		tracker.clear();
		expect(tracker.isSnoozed('app:slack', 100)).toBe(false);
	});

	it('builds a non-intrusive toast payload with start and dismiss actions', () => {
		const toast = buildCallDetectedToast(
			{ appName: 'Google Meet', callId: 'browser:meet.google.com' },
			{
				title: 'Call detected (Google Meet) — start recording?',
				body: 'Start meeting recording or dismiss for 30 min.',
				start: 'Start recording',
				dismiss: 'Dismiss',
			},
		);

		expect(toast.id).toBe('call-detect:browser:meet.google.com');
		expect(toast.kind).toBe('agent');
		expect(toast.actions).toEqual([
			{ id: 'call-record', label: 'Start recording', primary: true },
			{ id: 'call-dismiss', label: 'Dismiss' },
		]);
		expect(toast.data).toEqual({
			callId: 'browser:meet.google.com',
			appName: 'Google Meet',
		});
	});
});

describe('promise formatting', () => {
	it('formats made and received promises for task creation and export', () => {
		const made = {
			direction: 'made' as const,
			counterparty: 'Pete',
			text: 'Send the logs',
			dueHint: 'tomorrow',
			startMs: 65_000,
		};
		const received = {
			direction: 'received' as const,
			counterparty: 'Anna',
			text: 'Review the MR',
			dueHint: 'by Friday',
			startMs: 120_000,
		};

		expect(promiseTaskTitle(made)).toBe('[Promise] Send the logs (Pete)');
		expect(promiseTaskTitle(received)).toBe('[Waiting] Anna: Review the MR');
		expect(promiseTaskDescription(made, 'Weekly Sync')).toBe(
			'Promised to: Pete\nDue: tomorrow\nSource: meeting "Weekly Sync" at 01:05',
		);
		expect(promiseTaskDescription(received, 'Weekly Sync')).toBe(
			'Promised by: Anna\nDue: by Friday\nSource: meeting "Weekly Sync" at 02:00',
		);
		expect(
			promiseDraft({ title: 'Weekly Sync', startedAt: 0 }, made).text,
		).toBe('[01:05] [Promise] Send the logs (Pete)');

		const text = insightsToText({
			generatedAt: 0,
			model: 'qwen',
			source: 'builtin',
			remoteHost: null,
			language: 'en',
			summary: 'Synced',
			decisions: [],
			actionItems: [],
			openQuestions: [],
			noteSections: [],
			promises: [made, received],
		});
		expect(text).toContain('Promises');
		expect(text).toContain('[01:05] Made (Pete): Send the logs — tomorrow');
		expect(text).toContain(
			'[02:00] Received (Anna): Review the MR — by Friday',
		);
	});
});

describe('meetings i18n catalogs', () => {
	it('keeps EN and RU keys in sync for callDetect and promises', () => {
		expect(Object.keys(enMeetings.recorder.callDetect).sort()).toEqual(
			Object.keys(ruMeetings.recorder.callDetect).sort(),
		);
		expect(Object.keys(enMeetings.recorder.insights).sort()).toEqual(
			Object.keys(ruMeetings.recorder.insights).sort(),
		);
	});
});
