<template>
	<span
		v-if="summary.dots.length"
		class="inline-flex shrink-0 items-center gap-0.5"
		data-testid="routine-label-dots"
		:title="labels.map((l) => l.name).join(', ')"
	>
		<span
			v-for="l in summary.dots"
			:key="l.id"
			class="h-1.5 w-1.5 rounded-pill"
			:style="{ background: l.color }"
		/>
		<span v-if="summary.more" class="text-[9px] leading-none text-ink-subtle"
			>+{{ summary.more }}</span
		>
	</span>
</template>

<script setup lang="ts">
	import type { RoutineLabel } from '@/types/dailyRoutine';
	import { labelDots } from '@/utils/dailyRoutines/categoryMap';
	import { computed } from 'vue';

	const props = defineProps<{ labels: RoutineLabel[] }>();
	const summary = computed(() => labelDots(props.labels));
</script>
