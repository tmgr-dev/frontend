import { backlogTimerPrompt } from '@/utils/backlogTimerPrompt';

const statuses = [
	{ id: 1, name: 'Backlog', type: 'default' },
	{ id: 2, name: 'In progress', type: 'active' },
	{ id: 3, name: 'Review', type: 'active' },
	{ id: 4, name: 'Done', type: 'completed' },
];

describe('backlogTimerPrompt', () => {
	it('offers the first active status when the task sits in a backlog (default) status', () => {
		expect(
			backlogTimerPrompt({ title: 'Fix login', status_id: 1 }, statuses),
		).toEqual({
			targetStatus: statuses[1],
			title: 'Task in Backlog',
			message:
				'Task "Fix login" is in backlog. Switch to "In progress" status?',
		});
	});

	it('returns null when the task is already in a non-backlog status', () => {
		expect(
			backlogTimerPrompt({ title: 'x', status_id: 2 }, statuses),
		).toBeNull();
		expect(
			backlogTimerPrompt({ title: 'x', status_id: 4 }, statuses),
		).toBeNull();
	});

	it('returns null when the workspace has no active status to switch to', () => {
		const noActive = statuses.filter((s) => s.type !== 'active');
		expect(
			backlogTimerPrompt({ title: 'x', status_id: 1 }, noActive),
		).toBeNull();
	});

	it('skips a queue column and offers the first active one that counts as in progress (TM-1135)', () => {
		const withQueue = [
			{ id: 1, name: 'Backlog', type: 'default' },
			{
				id: 5,
				name: 'Ready',
				type: 'active',
				pivot: { counts_in_progress: false },
			},
			{
				id: 2,
				name: 'In progress',
				type: 'active',
				pivot: { counts_in_progress: true },
			},
		];
		expect(
			backlogTimerPrompt({ title: 'Fix login', status_id: 1 }, withQueue)
				?.targetStatus,
		).toBe(withQueue[2]);
	});

	it('offers no target when every active column is a queue, so the status stays (TM-1135)', () => {
		const onlyQueues = [
			{ id: 1, name: 'Backlog', type: 'default' },
			{
				id: 5,
				name: 'Ready',
				type: 'active',
				pivot: { counts_in_progress: false },
			},
			{
				id: 6,
				name: 'Review',
				type: 'active',
				pivot: { counts_in_progress: false },
			},
		];
		expect(
			backlogTimerPrompt({ title: 'Fix login', status_id: 1 }, onlyQueues),
		).toEqual({
			targetStatus: null,
			title: 'Task in Backlog',
			message:
				'Task "Fix login" is in backlog. No column on this board counts as in progress, so the status stays as it is. Move the task to the column you work in.',
		});
	});

	it('returns null when the task status is unknown or missing', () => {
		expect(
			backlogTimerPrompt({ title: 'x', status_id: 999 }, statuses),
		).toBeNull();
		expect(
			backlogTimerPrompt({ title: 'x', status_id: null }, statuses),
		).toBeNull();
		expect(
			backlogTimerPrompt({ title: 'x', status_id: 1 }, undefined),
		).toBeNull();
	});
});
