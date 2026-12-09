import { createLocalApi } from '../api';
import { dispatchLocal } from '../dispatch';
import { materializeDueInstances, ROUTINE_ID_BASE } from '../routines/service';
import { LATEST_SCHEMA, migrate, MIGRATIONS } from '../schema';
import type { LocalContext } from '../types';
import { memoryDb, nodeSqliteAvailable } from './nodeDb';

const describeSqlite = nodeSqliteAvailable ? describe : describe.skip;

describeSqlite('local daily-routines API on SQLite', () => {
	let ctx: LocalContext;
	let clock = new Date('2026-09-26T10:00:00');
	const api = createLocalApi();
	const call = async (method: string, url: string, body?: unknown) => {
		const res = await dispatchLocal(api, ctx, method, url, body);
		if (!res) throw new Error(`no local route for ${method} ${url}`);
		return res;
	};
	const data = async (method: string, url: string, body?: unknown) =>
		(await call(method, url, body)).data.data;

	beforeEach(async () => {
		clock = new Date('2026-09-26T10:00:00');
		ctx = {
			db: memoryDb(),
			workspace: {
				id: -42,
				name: 'Personal',
				code: 'local-personal',
				schema_version: 0,
				created_at: '',
				path: '/tmp/x',
				database: '/tmp/x/workspace.db',
			},
			user: { id: 7, name: 'Yurij', email: 'me@example.com' },
			now: () => clock,
			files: {
				url: (key: string) => `tmgrfile://localhost/test/${key}`,
				read: async () => new Blob(['bytes']),
				remove: async () => {},
			},
		};
		await migrate(ctx.db, clock.toISOString());
	});

	it('resolves the workspace id and starts every count at zero', async () => {
		expect(await data('GET', 'daily-routines/workspace')).toEqual({
			workspace_id: -42,
		});
		expect(await data('GET', 'daily-routines/tasks/count')).toEqual({
			count: 0,
		});
		expect(await data('GET', 'daily-routines/tasks/archived/count')).toEqual({
			count: 0,
		});
		expect(await data('GET', 'daily-routines/tasks/completed/count')).toEqual({
			count: 0,
		});
		expect(await data('GET', 'daily-routines/tasks')).toEqual([]);
	});

	it('creates a plain routine with a disjoint id and rejects a blank title', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Water plants',
			description: 'x',
		});
		expect(routine.id).toBeGreaterThan(ROUTINE_ID_BASE);
		expect(routine.title).toBe('Water plants');
		expect(routine.is_daily_routine).toBe(true);
		expect(routine.daily_routine).toBe(true);
		expect(routine.workspace_id).toBe(-42);
		expect(
			(await call('POST', 'daily-routines/tasks', { title: '  ' })).status,
		).toBe(422);

		const second = await data('POST', 'daily-routines/tasks', {
			title: 'Second',
		});
		expect(second.id).toBe(routine.id + 1);
	});

	it('creates a recurring routine with a pattern and an initial instance', async () => {
		// The initial instance's time comes from the request's own scheduled_time, not
		// from recurrence.time — matching the Java DTO (RoutineTaskRequest.resolveScheduledTime()).
		const created = await call('POST', 'daily-routines/tasks/recurring', {
			title: 'Standup',
			recurrence: {
				frequency: 'DAILY',
				interval: 1,
				time: { hours: 9, minutes: 30 },
			},
			scheduled_date: '2026-09-26',
			scheduled_time: { hours: 9, minutes: 30 },
		});
		expect(created.status).toBe(201);
		const routine = created.data.data;
		const instances = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);
		expect(instances).toHaveLength(1);
		expect(instances[0].scheduled_for).toBe('2026-09-26T09:30:00Z');
	});

	it('quick-creates an undated routine without an instance when no time is given', async () => {
		const created = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Quick one',
		});
		expect(
			await data('GET', `daily-routines/tasks/${created.id}/instances`),
		).toEqual([]);

		const nearDate = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Near',
			date: '2026-09-27',
		});
		expect(
			await data('GET', `daily-routines/tasks/${nearDate.id}/instances`),
		).toEqual([]);

		const farDate = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Far',
			date: '2026-10-05',
		});
		const farInstances = await data(
			'GET',
			`daily-routines/tasks/${farDate.id}/instances`,
		);
		expect(farInstances[0].scheduled_for).toBe('2026-10-05T00:00:00Z');

		const withTime = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Timed',
			date: '2026-10-01',
			time: '08:15',
		});
		const timedInstances = await data(
			'GET',
			`daily-routines/tasks/${withTime.id}/instances`,
		);
		expect(timedInstances[0].scheduled_for).toBe('2026-10-01T08:15:00Z');

		const timedToday = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Today 9',
			time: '09:00',
		});
		expect(
			await data('GET', `daily-routines/tasks/${timedToday.id}/instances`),
		).toHaveLength(1);
	});

	it('expands an undated quick-added routine on today only', async () => {
		const created = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Someday',
		});
		const titles = async (from: string, to: string) =>
			(await data('GET', `daily-routines/expand?from=${from}&to=${to}`)).map(
				(e: any) => e.title,
			);
		expect(await titles('2026-09-26', '2026-09-26')).toContain('Someday');
		expect(await titles('2026-09-25', '2026-09-25')).not.toContain('Someday');
		expect(created.id).toBeGreaterThan(ROUTINE_ID_BASE);
	});

	it('makes a routine undated via unscheduled:true, keeping completed instances', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Dated',
		});
		await data('PUT', `daily-routines/tasks/${routine.id}`, {
			scheduled_date: '2026-09-30',
			scheduled_time: { hours: 9, minutes: 0 },
		});
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toHaveLength(1);
		await data('PUT', `daily-routines/tasks/${routine.id}`, {
			title: 'Dated',
			unscheduled: true,
			scheduled_date: '2026-10-09',
		});
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toEqual([]);

		const done = await data('POST', 'daily-routines/tasks', { title: 'Done' });
		await data('PUT', `daily-routines/tasks/${done.id}`, {
			scheduled_date: '2026-09-30',
		});
		await data('POST', `daily-routines/tasks/${done.id}/complete-on`, {
			date: '2026-09-30',
		});
		await data('PUT', `daily-routines/tasks/${done.id}`, { unscheduled: true });
		expect(
			await data('GET', `daily-routines/tasks/${done.id}/instances`),
		).toHaveLength(1);
	});

	it('un-completing an undated routine deletes its only midnight instance', async () => {
		const routine = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Undated',
		});
		const on = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete-on`,
			{ date: '2026-09-26' },
		);
		expect(on.completed).toBe(true);
		expect(on.instance_id).not.toBeNull();
		const off = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete-on`,
			{ date: '2026-09-26' },
		);
		expect(off).toMatchObject({
			instance_id: null,
			completed: false,
			status: 'PENDING',
		});
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toEqual([]);
	});

	it('un-completing a dated no-time routine created earlier keeps it as a pending instance', async () => {
		const routine = await data('POST', 'daily-routines/tasks/quick', {
			title: 'Next week',
			date: '2026-10-01',
		});
		clock = new Date('2026-09-26T12:00:00');
		await data('POST', `daily-routines/tasks/${routine.id}/complete-on`, {
			date: '2026-10-01',
		});
		const off = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete-on`,
			{ date: '2026-10-01' },
		);
		expect(off).toMatchObject({ completed: false, status: 'PENDING' });
		expect(off.instance_id).not.toBeNull();
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toHaveLength(1);
	});

	it('clears the routine own date and time when made unscheduled', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Plain',
		});
		await ctx.db.execute(
			`UPDATE routines SET scheduled_date = '2026-09-20', scheduled_time = '09:00:00' WHERE id = ?`,
			[routine.id],
		);
		await data('PUT', `daily-routines/tasks/${routine.id}`, {
			unscheduled: true,
		});
		const [row] = await ctx.db.select<any>(
			`SELECT scheduled_date, scheduled_time FROM routines WHERE id = ?`,
			[routine.id],
		);
		expect(row).toEqual({ scheduled_date: null, scheduled_time: null });
	});

	it('lists only active (non-archived, non-deleted) routines newest first', async () => {
		const a = await data('POST', 'daily-routines/tasks', { title: 'A' });
		const b = await data('POST', 'daily-routines/tasks', { title: 'B' });
		await call('POST', `daily-routines/tasks/${a.id}/archive`);
		expect(
			(await data('GET', 'daily-routines/tasks')).map((r: any) => r.id),
		).toEqual([b.id]);
		expect(await data('GET', 'daily-routines/tasks/count')).toEqual({
			count: 1,
		});
		expect(await data('GET', 'daily-routines/tasks/archived/count')).toEqual({
			count: 1,
		});
	});

	it('404s reading, updating, completing or listing instances of an archived or missing routine', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Gone soon',
		});
		await call('POST', `daily-routines/tasks/${routine.id}/archive`);
		expect(
			(await call('GET', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(404);
		expect(
			(await call('PUT', `daily-routines/tasks/${routine.id}`, { title: 'x' }))
				.status,
		).toBe(404);
		expect(
			(await call('POST', `daily-routines/tasks/${routine.id}/complete`))
				.status,
		).toBe(404);
		expect(
			(await call('GET', `daily-routines/tasks/${routine.id}/instances`))
				.status,
		).toBe(404);
		expect(
			(await call('GET', 'daily-routines/tasks/999999999999')).status,
		).toBe(404);
	});

	it('updates title/description/category/duration and reflects them back', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Draft',
		});
		const updated = await data('PUT', `daily-routines/tasks/${routine.id}`, {
			title: 'Final',
			description: 'Notes',
			routine_category: 'health',
			approximately_time: 45,
		});
		expect(updated).toMatchObject({
			title: 'Final',
			description: 'Notes',
			routine_category: 'health',
			approximately_time: 45,
		});
	});

	it('is_recurring:false removes the pattern; a scheduled_date creates or updates the one-off instance', async () => {
		const routine = await call('POST', 'daily-routines/tasks/recurring', {
			title: 'Weekly sync',
			recurrence: {
				frequency: 'WEEKLY',
				days_of_week: ['MON'],
				interval: 1,
				time: { hours: 9, minutes: 0 },
			},
		}).then((r) => r.data.data);

		await data('PUT', `daily-routines/tasks/${routine.id}`, {
			title: 'Weekly sync',
			is_recurring: false,
			scheduled_date: '2026-09-28',
			scheduled_time: { hours: 14, minutes: 0 },
		});
		const expanded = await data(
			'GET',
			'daily-routines/expand?from=2026-09-28&to=2026-09-28',
		);
		expect(expanded).toHaveLength(1);
		expect(expanded[0].frequency).toBeNull();
		expect(expanded[0].time).toBe('14:00');

		await data('PUT', `daily-routines/tasks/${routine.id}`, {
			title: 'Weekly sync',
			scheduled_date: '2026-09-28',
			scheduled_time: null,
		});
		const unscheduled = await data(
			'GET',
			'daily-routines/expand?from=2026-09-28&to=2026-09-28',
		);
		expect(unscheduled[0].time).toBeNull();
	});

	it('deletes a routine (204), after which it is gone from GET and the list', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Bye',
		});
		expect(
			(await call('DELETE', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(204);
		expect(
			(await call('GET', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(404);
		expect(await data('GET', 'daily-routines/tasks')).toEqual([]);
	});

	it('deletes an already-archived routine but not one already deleted', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Archived then gone',
		});
		await call('POST', `daily-routines/tasks/${routine.id}/archive`);
		expect(
			(await call('DELETE', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(204);
		expect(
			(await call('DELETE', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(404);
	});

	it('toggles completion for today via complete, and for an explicit date via complete-on', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Meditate',
		});
		const first = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete`,
		);
		expect(first.status).toBe('COMPLETED');
		const second = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete`,
		);
		expect(second.status).toBe('PENDING');

		const onDate = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/complete-on`,
			{ date: '2026-10-05' },
		);
		expect(onDate).toMatchObject({
			task_id: routine.id,
			date: '2026-10-05',
			status: 'COMPLETED',
			completed: true,
		});
	});

	it('lists, completes, skips and deletes instances by id, scoped to their routine', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Meds',
			recurrence: { frequency: 'DAILY', interval: 1 },
			scheduled_date: '2026-09-26',
		});
		const other = await data('POST', 'daily-routines/tasks', {
			title: 'Other',
		});
		const [instance] = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);

		expect(
			(
				await call(
					'POST',
					`daily-routines/tasks/${other.id}/instances/${instance.id}/complete`,
				)
			).status,
		).toBe(404);
		const completed = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}/complete`,
		);
		expect(completed.status).toBe('COMPLETED');
		const skipped = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}/skip`,
		);
		expect(skipped.status).toBe('SKIPPED');

		expect(
			(
				await call(
					'DELETE',
					`daily-routines/tasks/${routine.id}/instances/${instance.id}`,
				)
			).status,
		).toBe(204);
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toEqual([]);
	});

	it('reschedules a numeric instance (keeping its time when none is given) and a virtual one', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Run',
			recurrence: {
				frequency: 'DAILY',
				interval: 1,
				time: { hours: 7, minutes: 0 },
			},
			scheduled_date: '2026-09-26',
			scheduled_time: { hours: 7, minutes: 0 },
		});
		const [instance] = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);

		const moved = await data(
			'PATCH',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}`,
			{
				scheduled_for: '2026-09-27',
			},
		);
		expect(moved.scheduled_for).toBe('2026-09-27T07:00:00Z');

		const virtual = await data(
			'PATCH',
			`daily-routines/tasks/${routine.id}/instances/virtual`,
			{
				scheduled_for: '2026-09-30 08:15:00',
			},
		);
		expect(virtual.scheduled_for).toBe('2026-09-30T08:15:00Z');
		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/instances`),
		).toHaveLength(2);
	});

	it('upserts a recurrence pattern via the legacy PUT .../pattern endpoint', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Legacy pattern',
		});
		const pattern = await data(
			'PUT',
			`daily-routines/tasks/${routine.id}/pattern`,
			{
				frequency: 'WEEKLY',
				interval: 2,
				days_of_week: ['mon', 'wed'],
				time: { hours: 6, minutes: 0 },
			},
		);
		expect(pattern).toMatchObject({
			task_id: routine.id,
			frequency: 'WEEKLY',
			interval: 2,
		});
		expect(pattern.days_of_week).toEqual(['MON', 'WED']);
		expect(
			(
				await call('PUT', `daily-routines/tasks/${routine.id}/pattern`, {
					frequency: 'NONE',
				})
			).status,
		).toBe(422);
	});

	it('reports task stats and the upcoming instance feed', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Journaling',
			recurrence: { frequency: 'DAILY', interval: 1 },
			scheduled_date: '2026-09-26',
		});
		const [instance] = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);
		await call(
			'POST',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}/complete`,
		);

		expect(
			await data('GET', `daily-routines/tasks/${routine.id}/stats`),
		).toEqual({
			total: 1,
			completed: 1,
			skipped: 0,
		});
		const upcoming = await data(
			'GET',
			'daily-routines/tasks/upcoming?limit=10',
		);
		expect(upcoming.map((i: any) => i.task_id)).toContain(routine.id);
	});

	it('expands a daily pattern across the range and honours the instance status override', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Daily walk',
			recurrence: {
				frequency: 'DAILY',
				interval: 1,
				time: { hours: 7, minutes: 0 },
				duration_min: 20,
			},
			scheduled_date: '2026-09-26',
		});
		const [instance] = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);
		await call(
			'POST',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}/complete`,
		);

		const entries = await data(
			'GET',
			'daily-routines/expand?from=2026-09-26&to=2026-09-28',
		);
		expect(entries.map((e: any) => e.date)).toEqual([
			'2026-09-26',
			'2026-09-27',
			'2026-09-28',
		]);
		expect(entries[0]).toMatchObject({
			status: 'completed',
			completed: true,
			virtual: false,
			instance_id: instance.id,
		});
		expect(entries[1]).toMatchObject({
			status: 'pending',
			completed: false,
			virtual: true,
			instance_id: null,
		});
		expect(entries[0].routine_category).toEqual({
			id: 'none',
			name: 'General',
			color: '#888888',
		});
	});

	it('expands an orphan instance (pattern removed) and a plain unscheduled routine on today', async () => {
		const orphan = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Orphan',
			recurrence: { frequency: 'DAILY', interval: 1 },
			scheduled_date: '2026-09-27',
		});
		await data('PUT', `daily-routines/tasks/${orphan.id}`, {
			title: 'Orphan',
			is_recurring: false,
		});

		const plain = await data('POST', 'daily-routines/tasks', {
			title: 'Someday',
		});

		const entries = await data(
			'GET',
			'daily-routines/expand?from=2026-09-26&to=2026-09-27',
		);
		const orphanEntry = entries.find((e: any) => e.task_id === orphan.id);
		expect(orphanEntry).toMatchObject({
			date: '2026-09-27',
			virtual: false,
			frequency: null,
		});

		const todayEntries = await data(
			'GET',
			'daily-routines/expand?from=2026-09-26&to=2026-09-26',
		);
		const plainEntry = todayEntries.find((e: any) => e.task_id === plain.id);
		expect(plainEntry).toMatchObject({
			date: '2026-09-26',
			virtual: true,
			time: null,
		});
	});

	it('uses device-local "today" for a plain routine, not toISOString().slice(0,10)', async () => {
		// Pick a local instant guaranteed to sit on the other side of the UTC day
		// boundary from the local one, whichever way this machine's TZ leans, so the
		// test would fail if `today` were ever computed via toISOString().slice(0,10).
		const offsetMinutes = new Date(2026, 8, 26).getTimezoneOffset();
		clock =
			offsetMinutes > 0
				? new Date(2026, 8, 26, 23, 45, 0) // local behind UTC: late local = next-day UTC
				: offsetMinutes < 0
					? new Date(2026, 8, 27, 0, 15, 0) // local ahead of UTC: early local = prev-day UTC
					: new Date(2026, 8, 26, 12, 0, 0); // no offset: nothing to prove either way
		const localToday = `${clock.getFullYear()}-${String(
			clock.getMonth() + 1,
		).padStart(2, '0')}-${String(clock.getDate()).padStart(2, '0')}`;
		const utcToday = clock.toISOString().slice(0, 10);
		if (offsetMinutes !== 0) expect(localToday).not.toBe(utcToday);

		const plain = await data('POST', 'daily-routines/tasks', {
			title: 'Near midnight',
		});
		const entries = await data(
			'GET',
			`daily-routines/expand?from=${localToday}&to=${localToday}`,
		);
		expect(entries.find((e: any) => e.task_id === plain.id)?.date).toBe(
			localToday,
		);
		expect(
			entries.some((e: any) => e.task_id === plain.id && e.date === utcToday),
		).toBe(offsetMinutes === 0);
	});

	describe('with an explicit time zone', () => {
		const zone = (tz: string) => {
			ctx = { ...ctx, timeZone: () => tz };
		};
		const plainDate = async (title: string, day: string) => {
			const plain = await data('POST', 'daily-routines/tasks', { title });
			const entries = await data(
				'GET',
				`daily-routines/expand?from=${day}&to=${day}`,
			);
			return entries.find((e: any) => e.task_id === plain.id)?.date;
		};

		it('puts a plain routine on the zone day, not the device day', async () => {
			clock = new Date('2026-06-10T15:30:00Z');
			zone('Asia/Tokyo');
			expect(await plainDate('Tokyo day', '2026-06-11')).toBe('2026-06-11');
			expect(await plainDate('Not device day', '2026-06-10')).toBeUndefined();
		});

		it('materializes the next instance against zone wall time', async () => {
			clock = new Date('2026-06-10T15:30:00Z');
			zone('Asia/Tokyo');
			const routine = await data('POST', 'daily-routines/tasks/recurring', {
				title: 'Tokyo morning',
				recurrence: {
					frequency: 'DAILY',
					interval: 1,
					time: { hours: 9, minutes: 0 },
				},
				scheduled_date: '2026-06-10',
			});
			await materializeDueInstances(ctx);
			const instances = await data(
				'GET',
				`daily-routines/tasks/${routine.id}/instances`,
			);
			const days = instances.map((i: any) => i.scheduled_for.slice(0, 10));
			expect(days).toContain('2026-06-11');
		});

		it('follows the Warsaw clock across spring forward', async () => {
			clock = new Date('2026-03-28T23:30:00Z');
			zone('Europe/Warsaw');
			expect(await plainDate('Spring', '2026-03-29')).toBe('2026-03-29');
		});

		it('follows the Warsaw clock after fall back', async () => {
			clock = new Date('2026-10-25T22:30:00Z');
			zone('Europe/Warsaw');
			expect(await plainDate('Autumn', '2026-10-25')).toBe('2026-10-25');
			expect(await plainDate('Autumn next', '2026-10-26')).toBeUndefined();
		});
	});

	it('builds year-stats by date from the same expansion', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Stretch',
			recurrence: { frequency: 'DAILY', interval: 1 },
			scheduled_date: '2026-09-26',
		});
		const [instance] = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);
		await call(
			'POST',
			`daily-routines/tasks/${routine.id}/instances/${instance.id}/complete`,
		);

		const stats = await data(
			'GET',
			'daily-routines/expand/stats?from=2026-09-26&to=2026-09-27',
		);
		expect(stats['2026-09-26']).toEqual({ fires: 1, completed: 1 });
		expect(stats['2026-09-27']).toEqual({ fires: 1, completed: 0 });
	});

	it('converts a routine into a regular task in the current workspace, honouring category and ticket numbering', async () => {
		const category = await data('POST', 'project_categories', {
			title: 'Habits',
			code: 'hb',
		});
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Read',
			approximately_time: 15,
		});

		expect(
			(
				await call('POST', `daily-routines/tasks/${routine.id}/convert`, {
					workspace_id: 999,
				})
			).status,
		).toBe(409);

		const task = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/convert`,
			{
				workspace_id: -42,
				project_category_id: category.id,
			},
		);
		expect(task).toMatchObject({
			title: 'Read',
			category_tasks_sequence_id: 1,
			approximately_time: 15,
		});
		expect(
			(await call('GET', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(404);
	});

	it('converts a routine that has no estimate', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Stretch',
		});

		const task = await data(
			'POST',
			`daily-routines/tasks/${routine.id}/convert`,
			{
				workspace_id: -42,
			},
		);
		expect(task).toMatchObject({ title: 'Stretch', approximately_time: 0 });
	});

	it('routes PUT/PATCH tasks/:id for a routine id to the routine, honouring only title and approximately_time', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Resize me',
		});
		await call('PUT', `tasks/${routine.id}`, {
			approximately_time: 90,
			status_id: 999999,
		});
		const reloaded = await data('GET', `daily-routines/tasks/${routine.id}`);
		expect(reloaded.approximately_time).toBe(90);
		expect(reloaded.status_id).toBeNull();

		await call('PATCH', `tasks/${routine.id}`, { title: 'Renamed' });
		expect(
			(await data('GET', `daily-routines/tasks/${routine.id}`)).title,
		).toBe('Renamed');
	});

	it('404s GET/DELETE tasks/:id for a routine id instead of touching the tasks table', async () => {
		const routine = await data('POST', 'daily-routines/tasks', {
			title: 'Untouchable',
		});
		expect((await call('GET', `tasks/${routine.id}`)).status).toBe(404);
		expect((await call('DELETE', `tasks/${routine.id}`)).status).toBe(404);
		expect(
			(await call('GET', `daily-routines/tasks/${routine.id}`)).status,
		).toBe(200);
	});

	it('materializes the next due instance for a recurring routine', async () => {
		const routine = await data('POST', 'daily-routines/tasks/recurring', {
			title: 'Daily pill',
			recurrence: {
				frequency: 'DAILY',
				interval: 1,
				time: { hours: 8, minutes: 0 },
			},
		});
		clock = new Date('2026-09-27T07:00:00');
		const created = await materializeDueInstances(ctx);
		expect(created).toBe(1);
		const instances = await data(
			'GET',
			`daily-routines/tasks/${routine.id}/instances`,
		);
		expect(instances.some((i: any) => i.scheduled_date === '2026-09-27')).toBe(
			true,
		);

		const again = await materializeDueInstances(ctx);
		expect(again).toBe(0);
	});

	describe('routine labels', () => {
		const labels = () => data('GET', 'daily-routines/labels');
		const byName = async (name: string) =>
			(await labels()).find((l: any) => l.name === name);
		const create = async (body: unknown) =>
			call('POST', 'daily-routines/labels', body);
		const routineCount = async () =>
			Number((await data('GET', 'daily-routines/tasks/count')).count);

		it('starts with the five built-ins in order', async () => {
			expect(await labels()).toEqual([
				{
					id: 1,
					name: 'Work',
					color: '#5b8cff',
					builtin_key: 'work',
					position: 0,
				},
				{
					id: 2,
					name: 'Health',
					color: '#22c55e',
					builtin_key: 'health',
					position: 1,
				},
				{
					id: 3,
					name: 'Learn',
					color: '#a78bfa',
					builtin_key: 'learn',
					position: 2,
				},
				{
					id: 4,
					name: 'Home',
					color: '#f5b54a',
					builtin_key: 'home',
					position: 3,
				},
				{
					id: 5,
					name: 'Social',
					color: '#ec4899',
					builtin_key: 'social',
					position: 4,
				},
			]);
		});

		it('creates, renames, recolors and deletes labels with the backend rules', async () => {
			const made = await create({ name: '  Garden ', color: '#14B8A6' });
			expect(made.status).toBe(201);
			expect(made.data.data).toMatchObject({
				name: 'Garden',
				color: '#14b8a6',
				builtin_key: null,
				position: 5,
			});
			const id = made.data.data.id;
			expect((await create({ name: 'garden', color: '#14b8a6' })).status).toBe(
				422,
			);
			expect((await create({ name: 'work', color: '#14b8a6' })).status).toBe(
				422,
			);
			expect((await create({ name: 'No color' })).status).toBe(422);
			expect((await create({ name: 'Bad', color: 'red' })).status).toBe(422);
			expect((await create({ name: '   ', color: '#14b8a6' })).status).toBe(
				422,
			);
			expect(
				(await create({ name: 'x'.repeat(33), color: '#14b8a6' })).status,
			).toBe(422);
			expect(
				(await create({ name: 'x'.repeat(32), color: '#14b8a6' })).status,
			).toBe(201);

			const patched = await call('PATCH', `daily-routines/labels/${id}`, {
				name: 'Yard',
				color: '#F97316',
				position: 9,
			});
			expect(patched.data.data).toMatchObject({
				id,
				name: 'Yard',
				color: '#f97316',
				position: 9,
			});
			expect(
				(await call('PATCH', `daily-routines/labels/${id}`, { name: 'HEALTH' }))
					.status,
			).toBe(422);
			expect(
				(await call('PATCH', `daily-routines/labels/${id}`, { name: 'YARD' }))
					.status,
			).toBe(200);
			expect(
				(await call('PATCH', 'daily-routines/labels/999', { name: 'A' }))
					.status,
			).toBe(404);

			expect((await call('DELETE', `daily-routines/labels/${id}`)).status).toBe(
				204,
			);
			expect((await call('DELETE', `daily-routines/labels/${id}`)).status).toBe(
				404,
			);
			expect((await labels()).some((l: any) => l.id === id)).toBe(false);
		});

		it('refuses a 51st label', async () => {
			for (let i = 0; i < 45; i++)
				expect((await create({ name: `L${i}`, color: '#14b8a6' })).status).toBe(
					201,
				);
			expect((await labels()).length).toBe(50);
			const over = await create({ name: 'One more', color: '#14b8a6' });
			expect(over.status).toBe(422);
			expect(over.data.message).toBe('At most 50 labels');
		});

		it('round-trips routine_label_ids in order and derives the legacy category', async () => {
			const garden = (await create({ name: 'Garden', color: '#14b8a6' })).data
				.data;
			const health = await byName('Health');
			const routine = await data('POST', 'daily-routines/tasks', {
				title: 'Mix',
				routine_label_ids: [garden.id, health.id, garden.id],
			});
			expect(routine.routine_labels).toEqual([
				{ id: garden.id, name: 'Garden', color: '#14b8a6', builtin_key: null },
				{
					id: health.id,
					name: 'Health',
					color: '#22c55e',
					builtin_key: 'health',
				},
			]);
			expect(routine.routine_category).toBe('none');

			const swapped = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_label_ids: [health.id, garden.id],
			});
			expect(swapped.routine_labels.map((l: any) => l.id)).toEqual([
				health.id,
				garden.id,
			]);
			expect(swapped.routine_category).toBe('health');

			const untouched = await data(
				'PUT',
				`daily-routines/tasks/${routine.id}`,
				{
					title: 'Mix 2',
					routine_label_ids: null,
				},
			);
			expect(untouched.routine_labels.length).toBe(2);
			const absent = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				title: 'Mix 3',
			});
			expect(absent.routine_labels.length).toBe(2);
			expect(
				(await data('GET', `daily-routines/tasks/${routine.id}`)).routine_labels
					.length,
			).toBe(2);
			expect(
				(await data('GET', 'daily-routines/tasks'))[0].routine_labels.map(
					(l: any) => l.id,
				),
			).toEqual([health.id, garden.id]);

			const cleared = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_label_ids: [],
			});
			expect(cleared.routine_labels).toEqual([]);
			expect(cleared.routine_category).toBe('none');
		});

		it('rejects bad label ids without writing anything', async () => {
			const before = await routineCount();
			const post = (ids: unknown) =>
				call('POST', 'daily-routines/tasks', {
					title: 'Nope',
					routine_label_ids: ids,
				});
			expect((await post([999])).status).toBe(422);
			expect((await post([1, null])).status).toBe(422);
			expect((await post('1')).status).toBe(422);
			const many: number[] = [];
			for (let i = 0; i < 6; i++)
				many.push(
					(await create({ name: `M${i}`, color: '#14b8a6' })).data.data.id,
				);
			const ids = [1, 2, 3, 4, 5, ...many];
			const tooMany = await post(ids);
			expect(tooMany.status).toBe(422);
			expect(tooMany.data.message).toBe('At most 10 labels per routine');
			expect((await post([1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2])).status).toBe(
				201,
			);
			expect(await routineCount()).toBe(before + 1);

			const routine = await data('POST', 'daily-routines/tasks', {
				title: 'Keep',
				routine_label_ids: [1],
			});
			const failed = await call('PUT', `daily-routines/tasks/${routine.id}`, {
				title: 'Changed',
				routine_label_ids: [999],
			});
			expect(failed.status).toBe(422);
			expect(failed.data.message).toBe(
				'routine_label_ids contains an unknown label',
			);
			const reread = await data('GET', `daily-routines/tasks/${routine.id}`);
			expect(reread.title).toBe('Keep');
			expect(reread.routine_labels.length).toBe(1);
		});

		it('maps an old client routine_category onto the labels', async () => {
			const garden = (await create({ name: 'Garden', color: '#14b8a6' })).data
				.data;
			const work = await byName('Work');
			const health = await byName('Health');
			const routine = await data('POST', 'daily-routines/tasks', {
				title: 'Old client',
				routine_category: 'work',
			});
			expect(routine.routine_labels.map((l: any) => l.id)).toEqual([work.id]);
			expect(routine.routine_category).toBe('work');

			await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_label_ids: [work.id, garden.id],
			});
			const same = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_category: 'work',
			});
			expect(same.routine_labels.map((l: any) => l.id)).toEqual([
				work.id,
				garden.id,
			]);

			const moved = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_category: 'health',
			});
			expect(moved.routine_labels.map((l: any) => l.id)).toEqual([
				health.id,
				garden.id,
			]);
			expect(moved.routine_category).toBe('health');

			const none = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_category: 'none',
			});
			expect(none.routine_labels.map((l: any) => l.id)).toEqual([garden.id]);
			expect(none.routine_category).toBe('none');

			expect(
				(
					await call('PUT', `daily-routines/tasks/${routine.id}`, {
						routine_category: 'bogus',
					})
				).status,
			).toBe(422);
			const winner = await data('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_category: 'work',
				routine_label_ids: [garden.id],
			});
			expect(winner.routine_labels.map((l: any) => l.id)).toEqual([garden.id]);
		});

		it('recomputes the category when a label is deleted and keeps the routine', async () => {
			const garden = (await create({ name: 'Garden', color: '#14b8a6' })).data
				.data;
			const health = await byName('Health');
			const routine = await data('POST', 'daily-routines/tasks', {
				title: 'Both',
				routine_label_ids: [health.id, garden.id],
			});
			expect(routine.routine_category).toBe('health');
			await call('DELETE', `daily-routines/labels/${health.id}`);
			const after = await data('GET', `daily-routines/tasks/${routine.id}`);
			expect(after.routine_labels.map((l: any) => l.id)).toEqual([garden.id]);
			expect(after.routine_category).toBe('none');
			await call('DELETE', `daily-routines/labels/${garden.id}`);
			expect(
				(await data('GET', `daily-routines/tasks/${routine.id}`))
					.routine_labels,
			).toEqual([]);
		});

		it('shows routine-wide labels on every expanded entry and lets a rename flow through', async () => {
			const health = await byName('Health');
			const routine = await data('POST', 'daily-routines/tasks/recurring', {
				title: 'Run',
				routine_label_ids: [health.id],
				recurrence: {
					frequency: 'DAILY',
					interval: 1,
					time: { hours: 7, minutes: 0 },
				},
			});
			await call('PATCH', `daily-routines/labels/${health.id}`, {
				name: 'Fitness',
				color: '#123456',
			});
			const entries = await data(
				'GET',
				'daily-routines/expand?from=2026-09-26&to=2026-09-28',
			);
			expect(entries.length).toBe(3);
			for (const entry of entries) {
				expect(entry.task_id).toBe(routine.id);
				expect(entry.routine_labels).toEqual([
					{
						id: health.id,
						name: 'Fitness',
						color: '#123456',
						builtin_key: 'health',
					},
				]);
				expect(entry.routine_category).toEqual({
					id: 'health',
					name: 'Fitness',
					color: '#123456',
				});
			}
			const plain = await data('POST', 'daily-routines/tasks', {
				title: 'Plain',
				scheduled_date: '2026-09-26',
			});
			await data('PUT', `daily-routines/tasks/${plain.id}`, {
				scheduled_date: '2026-09-26',
			});
			const all = await data(
				'GET',
				'daily-routines/expand?from=2026-09-26&to=2026-09-26',
			);
			expect(
				all.find((e: any) => e.task_id === plain.id).routine_labels,
			).toEqual([]);
		});

		it('does not split a series when only the labels change', async () => {
			const health = await byName('Health');
			const routine = await data('POST', 'daily-routines/tasks/recurring', {
				title: 'Series',
				recurrence: {
					frequency: 'DAILY',
					interval: 1,
					time: { hours: 7, minutes: 0 },
				},
			});
			const segments = async () =>
				Number(
					(
						await ctx.db.select<any>(
							'SELECT COUNT(*) AS n FROM routine_pattern_segments',
						)
					)[0].n,
				);
			const version = async () =>
				Number(
					(
						await ctx.db.select<any>(
							'SELECT series_version AS v FROM routine_patterns',
						)
					)[0].v,
				);
			const before = { segments: await segments(), version: await version() };
			for (const scope of ['following', 'all', 'single']) {
				const res = await call('PUT', `daily-routines/tasks/${routine.id}`, {
					routine_label_ids: [health.id],
					scope,
					occurrence_date: '2026-09-28',
				});
				expect(res.status).toBe(200);
				expect(res.data.data.routine_labels.map((l: any) => l.id)).toEqual([
					health.id,
				]);
				await call('PUT', `daily-routines/tasks/${routine.id}`, {
					routine_label_ids: [],
					scope,
					occurrence_date: '2026-09-28',
				});
			}
			expect({ segments: await segments(), version: await version() }).toEqual(
				before,
			);

			await call('PUT', `daily-routines/tasks/${routine.id}`, {
				routine_category: 'health',
				scope: 'following',
				occurrence_date: '2026-09-28',
			});
			expect({ segments: await segments(), version: await version() }).toEqual(
				before,
			);
			const entries = await data(
				'GET',
				'daily-routines/expand?from=2026-09-26&to=2026-09-30',
			);
			expect(entries.every((e: any) => e.routine_labels.length === 1)).toBe(
				true,
			);
		});

		it('seeds the built-ins on a fresh database and backfills routines when upgrading from v15', async () => {
			const old = memoryDb();
			for (const migration of MIGRATIONS.filter((m) => m.version <= 15))
				for (const statement of migration.statements)
					await old.execute(statement);
			await old.execute(
				`INSERT INTO meta (key, value) VALUES ('schema_version', '15')`,
			);
			const insert = (id: number, category: string | null) =>
				old.execute(
					`INSERT INTO routines (id, title, routine_category, settings, created_at, updated_at) VALUES (?, ?, ?, '[]', 'x', 'x')`,
					[id, `R${id}`, category],
				);
			await insert(1, 'work');
			await insert(2, 'social');
			await insert(3, 'none');
			await insert(4, null);
			await insert(5, 'bogus');
			expect(await migrate(old, '2026-12-01T00:00:00Z')).toBe(LATEST_SCHEMA);
			const seeded = await old.select<any>(
				`SELECT name, color, builtin_key, position, created_at FROM routine_labels ORDER BY position`,
			);
			expect(seeded.map((l: any) => [l.builtin_key, l.name, l.color])).toEqual([
				['work', 'Work', '#5b8cff'],
				['health', 'Health', '#22c55e'],
				['learn', 'Learn', '#a78bfa'],
				['home', 'Home', '#f5b54a'],
				['social', 'Social', '#ec4899'],
			]);
			expect(
				seeded.every((l: any) => l.created_at === '2026-12-01T00:00:00Z'),
			).toBe(true);
			const links = await old.select<any>(
				`SELECT k.routine_id, l.builtin_key, k.position FROM routine_label_links k JOIN routine_labels l ON l.id = k.label_id ORDER BY k.routine_id`,
			);
			expect(links).toEqual([
				{ routine_id: 1, builtin_key: 'work', position: 0 },
				{ routine_id: 2, builtin_key: 'social', position: 0 },
			]);
			await old.execute(
				`UPDATE meta SET value = '15' WHERE key = 'schema_version'`,
			);
			await old.execute(
				`DELETE FROM routine_labels WHERE builtin_key = 'learn'`,
			);
			await migrate(old, '2026-12-02T00:00:00Z');
			expect(
				(await old.select<any>(`SELECT COUNT(*) AS n FROM routine_labels`))[0]
					.n,
			).toBe(5);
			expect(
				(
					await old.select<any>(`SELECT COUNT(*) AS n FROM routine_label_links`)
				)[0].n,
			).toBe(2);
		});
	});
});
