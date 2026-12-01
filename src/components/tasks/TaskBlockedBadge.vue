<template>
	<span
		v-if="blocked"
		class="inline-flex shrink-0 items-center gap-1 rounded bg-status-fix px-1.5 py-0.5 text-2xs font-semibold text-status-fix-fg"
		:title="title"
		data-testid="task-blocked-badge"
	>
		<span class="material-icons text-xs leading-none" aria-hidden="true"
			>block</span
		>
		{{ $t('tasks.blockedBadge.label') }}
		<span class="sr-only">{{ title }}</span>
	</span>
</template>

<script lang="ts">
	import { blockedTitle } from '@/utils/taskBlocked';
	import { computed, defineComponent, type PropType } from 'vue';

	/** TM-1142: a red "Blocked" badge, first in a card's badge row, with the date and reason in the tooltip. */
	export default defineComponent({
		name: 'TaskBlockedBadge',
		props: {
			task: {
				type: Object as PropType<{
					blocked?: boolean;
					blocked_at?: string | null;
					blocked_reason?: string | null;
				} | null>,
				default: null,
			},
		},
		setup(props) {
			return {
				blocked: computed(() => !!props.task?.blocked),
				title: computed(() => blockedTitle(props.task)),
			};
		},
	});
</script>
