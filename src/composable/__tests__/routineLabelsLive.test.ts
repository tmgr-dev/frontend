import { effectScope, reactive } from 'vue';
import { useRoutineLabelsLive } from '../useRoutineLabelsLive';

const subscribeToUser = jest.fn(
	(_userId: number, _handlers: any): string => 'sub-1',
);
const unsubscribeHandler = jest.fn();
jest.mock('../usePusher', () => ({
	usePusher: () => ({ subscribeToUser, unsubscribeHandler }),
}));
const onChanged = jest.fn();
const dispatch = jest.fn().mockResolvedValue(undefined);
const state = reactive<{ user: { id: number } | null }>({ user: { id: 7 } });
jest.mock('vuex', () => ({ useStore: () => ({ state, dispatch }) }));

beforeEach(() => {
	jest.clearAllMocks();
	state.user = { id: 7 };
});

const flush = async () => {
	for (let i = 0; i < 10; i++) await Promise.resolve();
};

test('labels event reloads labels then the view, scope disposal unsubscribes', async () => {
	const scope = effectScope();
	scope.run(() => useRoutineLabelsLive(onChanged));
	expect(subscribeToUser).toHaveBeenCalledWith(7, expect.any(Object));
	subscribeToUser.mock.calls[0][1].onRoutineLabelsChanged();
	await flush();
	expect(dispatch.mock.calls.map((c) => c[0])).toEqual(['routineLabels/load']);
	expect(onChanged).toHaveBeenCalledTimes(1);
	subscribeToUser.mock.calls[0][1].onReconnect();
	await flush();
	expect(onChanged).toHaveBeenCalledTimes(1);
	subscribeToUser.mock.calls[0][1].onReconnect();
	await flush();
	expect(onChanged).toHaveBeenCalledTimes(2);
	scope.stop();
	expect(unsubscribeHandler).toHaveBeenCalledWith('App.User.7', 'sub-1');
});

test('no subscription without a user', () => {
	state.user = null;
	const scope = effectScope();
	scope.run(() => useRoutineLabelsLive(onChanged));
	expect(subscribeToUser).not.toHaveBeenCalled();
	scope.stop();
});

test('event after disposal does not reload the view', async () => {
	const scope = effectScope();
	scope.run(() => useRoutineLabelsLive(onChanged));
	const handler = subscribeToUser.mock.calls[0][1].onRoutineLabelsChanged;
	handler();
	scope.stop();
	await flush();
	expect(onChanged).not.toHaveBeenCalled();
});

test('burst of events is coalesced into one extra refresh', async () => {
	const scope = effectScope();
	scope.run(() => useRoutineLabelsLive(onChanged));
	const handler = subscribeToUser.mock.calls[0][1].onRoutineLabelsChanged;
	handler();
	handler();
	handler();
	await flush();
	expect(dispatch).toHaveBeenCalledTimes(2);
	scope.stop();
});
