<template>
	<div
		v-if="labels.length"
		class="flex flex-wrap items-center gap-1.5"
		data-testid="routine-label-filter"
	>
		<button
			v-for="l in labels"
			:key="l.id"
			type="button"
			:aria-pressed="modelValue.includes(l.id)"
			class="inline-flex items-center gap-1.5 rounded-pill border px-2.5 py-1 text-xs font-medium transition-colors"
			:style="chipStyle(modelValue.includes(l.id), l.color)"
			:class="chipClass(modelValue.includes(l.id))"
			@click="toggle(l.id)"
		>
			<span class="h-1.5 w-1.5 rounded-pill" :style="{ background: l.color }" />
			{{ l.name }}
		</button>
		<button
			type="button"
			:aria-pressed="modelValue.includes(NO_LABEL)"
			class="inline-flex items-center rounded-pill border px-2.5 py-1 text-xs font-medium transition-colors"
			:style="chipStyle(modelValue.includes(NO_LABEL), NEUTRAL_COLOR)"
			:class="chipClass(modelValue.includes(NO_LABEL))"
			@click="toggle(NO_LABEL)"
		>
			{{ $t('dailyRoutine.labels.noLabel') }}
		</button>
		<button
			v-if="modelValue.length"
			type="button"
			class="text-xs text-ink-subtle underline hover:text-ink"
			@click="emit('update:modelValue', [])"
		>
			{{ $t('dailyRoutine.labels.clearFilter') }}
		</button>
		<label
			v-if="showGroup"
			class="ml-auto flex cursor-pointer items-center gap-1.5 text-xs text-ink-subtle"
		>
			<input
				type="checkbox"
				class="h-3.5 w-3.5 accent-brand"
				:checked="groupByLabel"
				data-testid="routine-group-by-label"
				@change="
					emit(
						'update:groupByLabel',
						($event.target as HTMLInputElement).checked,
					)
				"
			/>
			{{ $t('dailyRoutine.labels.groupBy') }}
		</label>
	</div>
</template>

<script setup lang="ts">
	import type { RoutineLabel } from '@/types/dailyRoutine';
	import {
		NEUTRAL_COLOR,
		NO_LABEL,
		type LabelFilterKey,
	} from '@/utils/dailyRoutines/categoryMap';

	const props = defineProps<{
		labels: RoutineLabel[];
		modelValue: LabelFilterKey[];
		showGroup?: boolean;
		groupByLabel?: boolean;
	}>();

	const emit = defineEmits<{
		(e: 'update:modelValue', value: LabelFilterKey[]): void;
		(e: 'update:groupByLabel', value: boolean): void;
	}>();

	function toggle(key: LabelFilterKey) {
		emit(
			'update:modelValue',
			props.modelValue.includes(key)
				? props.modelValue.filter((k) => k !== key)
				: [...props.modelValue, key],
		);
	}

	const chipStyle = (on: boolean, color: string) =>
		on ? { borderColor: color, background: color + '22' } : undefined;
	const chipClass = (on: boolean) =>
		on
			? 'text-ink'
			: 'border-line bg-surface-sunken text-ink-subtle hover:text-ink';
</script>
