import { usePusher } from '@/composable/usePusher';
import { getCurrentScope, onScopeDispose, watch } from 'vue';
import { useStore } from 'vuex';

export function useRoutineLabelsLive(onChanged: () => unknown): void {
	const store = useStore();
	const pusher = usePusher();
	let channel: string | null = null;
	let subscriptionId: string | null = null;

	const stop = () => {
		if (channel && subscriptionId)
			pusher.unsubscribeHandler(channel, subscriptionId);
		channel = null;
		subscriptionId = null;
	};

	const refresh = () => {
		void Promise.resolve()
			.then(() => store.dispatch('routineLabels/load'))
			.then(onChanged)
			.catch(() => undefined);
	};

	watch(
		() => store.state.user?.id as number | undefined,
		(userId) => {
			stop();
			if (!userId) return;
			const id = pusher.subscribeToUser(userId, {
				onRoutineLabelsChanged: refresh,
				onReconnect: refresh,
			});
			if (id) {
				channel = `App.User.${userId}`;
				subscriptionId = id;
			}
		},
		{ immediate: true },
	);

	if (getCurrentScope()) onScopeDispose(stop);
}
