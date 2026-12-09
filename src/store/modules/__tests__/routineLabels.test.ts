import routineLabelsModule from '../routineLabels';

jest.mock('@/actions/tmgr/routine-labels', () => ({
	getRoutineLabels: jest.fn(),
	createRoutineLabel: jest.fn(),
	updateRoutineLabel: jest.fn(),
	deleteRoutineLabel: jest.fn(),
}));

const api = jest.requireMock('@/actions/tmgr/routine-labels');
const { mutations, actions } = routineLabelsModule;

const l = (id: number, position: number) => ({
	id,
	name: `L${id}`,
	color: '#5b8cff',
	builtin_key: null,
	position,
});

beforeEach(() => jest.clearAllMocks());

test('load stores labels ordered by position', async () => {
	api.getRoutineLabels.mockResolvedValue([l(2, 1), l(1, 0)]);
	const commit = jest.fn();
	await actions.load({ commit, rootState: { sessionGeneration: 0 } });
	expect(commit).toHaveBeenCalledWith('setLabels', [l(2, 1), l(1, 0)]);
	const state = { labels: [] as any[], loaded: false };
	mutations.setLabels(state, [l(2, 1), l(1, 0)]);
	expect(state.labels.map((x) => x.id)).toEqual([1, 2]);
	expect(state.loaded).toBe(true);
});

test('create adds the label and returns it', async () => {
	api.createRoutineLabel.mockResolvedValue(l(3, 2));
	const commit = jest.fn();
	const label = await actions.create({ commit }, { name: 'L3', color: '#fff' });
	expect(label.id).toBe(3);
	expect(commit).toHaveBeenCalledWith('upsert', l(3, 2));
});

test('delete removes the label and reloads the visible range', async () => {
	api.deleteRoutineLabel.mockResolvedValue(undefined);
	const commit = jest.fn();
	const dispatch = jest.fn();
	await actions.remove({ commit, dispatch }, 4);
	expect(commit).toHaveBeenCalledWith('remove', 4);
	expect(dispatch).toHaveBeenCalledWith('refreshEntries');
	const state = { labels: [l(4, 0), l(5, 1)], loaded: true };
	mutations.remove(state, 4);
	expect(state.labels.map((x) => x.id)).toEqual([5]);
});
