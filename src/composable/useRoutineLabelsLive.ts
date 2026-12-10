import { usePusher } from '@/composable/usePusher';
import { getCurrentScope, onScopeDispose, watch } from 'vue';
import { useStore } from 'vuex';

export function useRoutineLabelsLive(): void {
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

	const refresh = async () => {
		await store.dispatch('routineLabels/load');
		await store.dispatch('routineLabels/refreshEntries');
	};

	watch(
		() => store.state.user?.id as number | undefined,
		(userId) => {
			stop();
			if (!userId) return;
			const id = pusher.subscribeToUser(userId, {
				onRoutineLabelsChanged: () => {
					void refresh().catch(() => undefined);
				},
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
