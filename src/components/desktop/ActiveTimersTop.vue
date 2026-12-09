<template>
	<div
		v-if="tasks.length > 1 && !activeScreen"
		data-testid="active-timers-top"
		class="fixed top-1.5 right-3 z-40 h-7 rounded-md border border-line bg-surface text-xs shadow-xs"
	>
		<ActiveTimers :tasks="tasks" side="bottom" />
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import ActiveTimers from './ActiveTimers.vue';
	import { activeScreen } from './rail/activeScreen';

	export default defineComponent({
		name: 'ActiveTimersTop',
		components: { ActiveTimers },
		props: {
			tasks: { type: Array, default: () => [] },
		},
		setup: () => ({ activeScreen }),
	});
</script>
