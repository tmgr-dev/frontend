import { usePusher } from '@/composable/usePusher';
import { getCurrentScope, onScopeDispose, watch } from 'vue';
import { useStore } from 'vuex';

export function useRoutineLabelsLive(onChanged: () => unknown): void {
	const store = useStore();
	const pusher = usePusher();
	let channel: string | null = null;
	let subscriptionId: string | null = null;

	let disposed = false;
	let running = false;
	let queued = false;
	let connectedOnce = false;

	const stop = () => {
		if (channel && subscriptionId)
			pusher.unsubscribeHandler(channel, subscriptionId);
		channel = null;
		subscriptionId = null;
	};

	const refresh = () => {
		if (running) {
			queued = true;
			return;
		}
		running = true;
		void Promise.resolve()
			.then(() => store.dispatch('routineLabels/load'))
			.then(() => (disposed ? undefined : onChanged()))
			.catch(() => undefined)
			.finally(() => {
				running = false;
				if (queued && !disposed) {
					queued = false;
					refresh();
				}
			});
	};

	const onReconnect = () => {
		if (connectedOnce) refresh();
		connectedOnce = true;
	};

	watch(
		() => store.state.user?.id as number | undefined,
		(userId) => {
			stop();
			connectedOnce = false;
			if (!userId) return;
			const id = pusher.subscribeToUser(userId, {
				onRoutineLabelsChanged: refresh,
				onReconnect,
			});
			if (id) {
				channel = `App.User.${userId}`;
				subscriptionId = id;
			}
		},
		{ immediate: true },
	);

	if (getCurrentScope())
		onScopeDispose(() => {
			disposed = true;
			stop();
		});
}
