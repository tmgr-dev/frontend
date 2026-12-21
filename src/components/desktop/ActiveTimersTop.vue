<template>
	<div
		v-if="tasks.length && (docked || !activeScreen)"
		data-testid="active-timers-top"
		class="flex h-7 min-w-0 shrink items-center rounded-md border border-line bg-surface text-xs shadow-xs"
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
			docked: { type: Boolean, default: false },
		},
		setup: () => ({ activeScreen }),
	});
</script>
