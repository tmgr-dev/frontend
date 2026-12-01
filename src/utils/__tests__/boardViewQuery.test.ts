import { boardViewQuery, withBoardView } from '@/utils/boardViewQuery';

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
});
