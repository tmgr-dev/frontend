<template>
	<div
		class="flex items-center gap-1.5 px-1 pt-1 text-[10px] font-bold tracking-wider text-ink-subtle uppercase"
		data-testid="routine-label-group"
	>
		<span
			v-if="group.label"
			class="h-1.5 w-1.5 rounded-pill"
			:style="{ background: group.label.color }"
		/>
		<span>{{ group.label?.name ?? $t('dailyRoutine.labels.noLabel') }}</span>
		<span>{{ group.entries.length }}</span>
	</div>
</template>

<script setup lang="ts">
	import type { RoutineEntry } from '@/types/dailyRoutine';
	import type { LabelGroup } from '@/utils/dailyRoutines/categoryMap';

	defineProps<{ group: LabelGroup<RoutineEntry> }>();
</script>
