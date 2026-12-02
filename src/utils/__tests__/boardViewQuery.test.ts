import {
	boardViewQuery,
	isBlockedFilterAllowed,
	resolveOnlyBlockedQuery,
	withBoardView,
} from '@/utils/boardViewQuery';

const filter = {
	selectedPriorities: [],
	prioritySort: false,
	selectedCategory: 0,
	searchText: null,
	selectedUser: 0,
	selectedPersona: '',
};

describe('boardViewQuery: blocked filter (TM-1142)', () => {
	it('stores the blocked filter in the query so saved views and links keep it', () => {
		expect(boardViewQuery({ ...filter, onlyBlocked: true })).toEqual({
			blocked: '1',
		});
		expect(boardViewQuery({ ...filter, onlyBlocked: false })).toEqual({});
		expect(boardViewQuery(filter)).toEqual({});
	});

	it('applies and clears the blocked key when a view is applied', () => {
		expect(withBoardView({ keep: 'yes' }, { blocked: '1' })).toEqual({
			keep: 'yes',
			blocked: '1',
		});
		expect(withBoardView({ keep: 'yes', blocked: '1' }, {})).toEqual({
			keep: 'yes',
		});
	});

	it('disallows the blocked filter on local-only accounts and local workspaces', () => {
		expect(isBlockedFilterAllowed(false, 42)).toBe(true);
		expect(isBlockedFilterAllowed(false, 0)).toBe(true);
		expect(isBlockedFilterAllowed(true, 42)).toBe(false);
		expect(isBlockedFilterAllowed(true, 0)).toBe(false);
		expect(isBlockedFilterAllowed(false, -1)).toBe(false);
		expect(isBlockedFilterAllowed(true, -1)).toBe(false);
	});

	it('ignores blocked=1 query and strips it from the URL when blocked filter is disallowed', () => {
		expect(resolveOnlyBlockedQuery({ blocked: '1' }, true)).toBe(true);
		expect(resolveOnlyBlockedQuery({ blocked: '0' }, true)).toBe(false);
		expect(resolveOnlyBlockedQuery({ blocked: '1' }, false)).toBe(false);
		expect(
			boardViewQuery({ ...filter, onlyBlocked: true }, { allowBlocked: false }),
		).toEqual({});
		expect(
			withBoardView(
				{ keep: 'yes', blocked: '1' },
				boardViewQuery(
					{ ...filter, onlyBlocked: true },
					{ allowBlocked: false },
				),
			),
		).toEqual({ keep: 'yes' });
	});
});
