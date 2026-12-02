import {
	columnWipLimit,
	countsAsInProgress,
	parseWipLimit,
	statusSavePlan,
	wipBadge,
	type StatusFormValues,
} from '@/utils/wipLimit';

const status = (id: number, wip_limit?: number | null) => ({
	id,
	type: 'active',
	pivot: { wip_limit },
});

describe('columnWipLimit', () => {
	it('reads the limit from the board pivot and treats null, missing or zero as none', () => {
		expect(columnWipLimit(status(1, 5))).toBe(5);
		expect(columnWipLimit(status(1, null))).toBeNull();
		expect(columnWipLimit(status(1))).toBeNull();
		expect(columnWipLimit(status(1, 0))).toBeNull();
		expect(columnWipLimit({ id: 1 })).toBeNull();
		expect(columnWipLimit(null)).toBeNull();
	});
});

describe('countsAsInProgress', () => {
	it('counts an active column unless the board turned it off, and never other types', () => {
		expect(countsAsInProgress({ type: 'active' })).toBe(true);
		expect(
			countsAsInProgress({
				type: 'active',
				pivot: { counts_in_progress: true },
			}),
		).toBe(true);
		expect(
			countsAsInProgress({
				type: 'active',
				pivot: { counts_in_progress: false },
			}),
		).toBe(false);
		expect(countsAsInProgress({ type: 'default' })).toBe(false);
		expect(
			countsAsInProgress({
				type: 'completed',
				pivot: { counts_in_progress: true },
			}),
		).toBe(false);
	});
});

describe('wipBadge', () => {
	it('shows the column count against the limit when the board is not filtered', () => {
		expect(
			wipBadge({ status: status(7, 3), taskCount: 2 }, false, null),
		).toEqual({
			count: 2,
			limit: 3,
			over: false,
			unfiltered: false,
		});
		expect(
			wipBadge({ status: status(7, 3), taskCount: 4 }, false, null)?.over,
		).toBe(true);
		expect(
			wipBadge({ status: status(7, 3), taskCount: 3 }, false, null)?.over,
		).toBe(false);
	});

	it('uses the unfiltered count when filters are on and waits for it to load', () => {
		const column = { status: status(7, 10), taskCount: 2 };
		expect(wipBadge(column, true, null)).toBeNull();
		expect(wipBadge(column, true, { 7: 15 })).toEqual({
			count: 15,
			limit: 10,
			over: true,
			unfiltered: true,
		});
		expect(wipBadge(column, true, {})?.count).toBe(0);
	});

	it('shows nothing for a column without a limit', () => {
		expect(
			wipBadge({ status: status(7, null), taskCount: 99 }, false, null),
		).toBeNull();
	});
});

describe('parseWipLimit', () => {
	it('accepts empty as no limit and whole numbers from 1 to 999', () => {
		expect(parseWipLimit('')).toBeNull();
		expect(parseWipLimit('  ')).toBeNull();
		expect(parseWipLimit(null)).toBeNull();
		expect(parseWipLimit('1')).toBe(1);
		expect(parseWipLimit(' 999 ')).toBe(999);
		expect(parseWipLimit(12)).toBe(12);
	});

	it('rejects zero, out-of-range, fractional and non-numeric values', () => {
		for (const value of ['0', '1000', '2.5', '-1', 'ten', '1e2']) {
			expect(parseWipLimit(value)).toBeUndefined();
		}
	});
});

describe('statusSavePlan', () => {
	const original: StatusFormValues = {
		name: 'Ready',
		type: 'active',
		color: '#111111',
		wipLimit: null,
		countsInProgress: true,
	};

	it('sends no PUT of the shared status when only the board settings changed', () => {
		expect(
			statusSavePlan(original, {
				...original,
				wipLimit: 10,
				countsInProgress: false,
			}),
		).toEqual({
			shared: null,
			board: { wip_limit: 10, counts_in_progress: false },
		});
	});

	it('sends only the shared fields when no board setting changed', () => {
		expect(statusSavePlan(original, { ...original, name: 'Queue' })).toEqual({
			shared: { name: 'Queue', type: 'active', color: '#111111' },
			board: null,
		});
	});

	it('sends nothing when nothing changed, and an explicit null to clear a limit', () => {
		expect(statusSavePlan(original, { ...original })).toEqual({
			shared: null,
			board: null,
		});
		expect(
			statusSavePlan(
				{ ...original, wipLimit: 4 },
				{ ...original, wipLimit: null },
			).board,
		).toEqual({ wip_limit: null });
	});

	it('sends the flag only for an active column', () => {
		expect(
			statusSavePlan(original, {
				...original,
				type: 'hidden',
				countsInProgress: false,
			}),
		).toEqual({
			shared: { name: 'Ready', type: 'hidden', color: '#111111' },
			board: null,
		});
	});

	it('creates the status and sends only board settings that differ from the defaults', () => {
		expect(statusSavePlan(null, { ...original })).toEqual({
			shared: { name: 'Ready', type: 'active', color: '#111111' },
			board: null,
		});
		expect(
			statusSavePlan(null, {
				...original,
				wipLimit: 3,
				countsInProgress: false,
			}).board,
		).toEqual({
			wip_limit: 3,
			counts_in_progress: false,
		});
	});
});
