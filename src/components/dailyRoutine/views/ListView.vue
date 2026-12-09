<template>
	<div class="flex flex-1 flex-col gap-4 overflow-auto">
		<section
			v-if="unscheduled.length || dragActive"
			class="rounded-card transition-colors"
			:class="
				hoverKey === `unsched:${todayIso}`
					? 'bg-brand/10 ring-1 ring-brand/40'
					: ''
			"
			data-dr-drop
			data-dr-kind="unscheduled"
			:data-dr-date="todayIso"
		>
			<header class="flex items-center justify-between gap-2 px-1 pb-2">
				<div
					class="text-[10px] font-bold tracking-wider text-ink-subtle uppercase"
				>
					{{ $t('dailyRoutine.unscheduled') }}
					<span class="text-ink-subtle">{{ unscheduled.length }}</span>
				</div>
				<button
					v-if="doneUnscheduledIdList.length > 0"
					type="button"
					class="rounded-pill border border-line bg-surface px-2.5 py-1 text-[10px] font-semibold tracking-wider text-ink-subtle uppercase hover:border-brand hover:text-brand"
					@click="$emit('archive-done-unscheduled', doneUnscheduledIdList)"
				>
					{{
						$t('dailyRoutine.archiveDone', { n: doneUnscheduledIdList.length })
					}}
				</button>
			</header>
			<div
				v-for="g in unscheduledGroups"
				:key="g.key"
				class="flex flex-col gap-1.5"
			>
				<LabelGroupHeader v-if="groupByLabel" :group="g" />
				<RoutineRow
					v-for="e in g.entries"
					:key="`u-${g.key}-${e.task_id}-${e.date}`"
					:entry="e"
					@toggle="$emit('toggle', e)"
					@edit="$emit('edit', e)"
					@delete="$emit('delete', e)"
					@archive="$emit('archive', e)"
					@select="$emit('select', e)"
					@context="$emit('context', $event)"
				/>
			</div>
		</section>
		<section
			class="rounded-card transition-colors"
			:class="
				hoverKey === `day:${todayIso}` ? 'bg-brand/10 ring-1 ring-brand/40' : ''
			"
			data-dr-drop
			data-dr-kind="day-cell"
			:data-dr-date="todayIso"
		>
			<header
				class="px-1 pb-2 text-[10px] font-bold tracking-wider text-brand uppercase"
			>
				{{ $t('dailyRoutine.today') }}
				<span class="text-ink-subtle">{{ scheduled.length }}</span>
			</header>
			<div
				v-for="g in scheduledGroups"
				:key="g.key"
				class="flex flex-col gap-1.5"
				:class="groupByLabel ? 'mb-2' : ''"
			>
				<LabelGroupHeader v-if="groupByLabel" :group="g" />
				<RoutineRow
					v-for="e in g.entries"
					:key="`t-${g.key}-${e.task_id}-${e.date}`"
					:entry="e"
					@toggle="$emit('toggle', e)"
					@edit="$emit('edit', e)"
					@delete="$emit('delete', e)"
					@archive="$emit('archive', e)"
					@select="$emit('select', e)"
					@context="$emit('context', $event)"
				/>
			</div>
		</section>
	</div>
</template>

<script setup lang="ts">
	import { useRoutineDrag } from '@/composable/useRoutineDrag';
	import { useRoutineLabels } from '@/composable/useRoutineLabels';
	import type { RoutineEntry } from '@/types/dailyRoutine';
	import {
		groupByLabel as groupEntriesByLabel,
		type LabelGroup,
	} from '@/utils/dailyRoutines/categoryMap';
	import { doneUnscheduledIds } from '@/utils/dailyRoutines/archiveDone';
	import { sortUnscheduledNewestFirst } from '@/utils/dailyRoutines/sortRoutines';
	import { currentTimeZone, todayIn } from '@/utils/timezone';
	import { computed } from 'vue';
	import LabelGroupHeader from '../LabelGroupHeader.vue';
	import RoutineRow from '../RoutineRow.vue';

	const { active, hoverKey } = useRoutineDrag();
	const dragActive = computed(() => !!active.value);

	const todayIso = computed(() => todayIn(currentTimeZone()));

	const props = defineProps<{
		entries: RoutineEntry[];
		groupByLabel?: boolean;
	}>();

	const { userLabels } = useRoutineLabels();

	defineEmits<{
		(e: 'toggle', entry: RoutineEntry): void;
		(e: 'edit', entry: RoutineEntry): void;
		(e: 'delete', entry: RoutineEntry): void;
		(e: 'select', entry: RoutineEntry): void;
		(e: 'archive', entry: RoutineEntry): void;
		(e: 'archive-done-unscheduled', ids: number[]): void;
		(
			e: 'context',
			payload: { entry: RoutineEntry; x: number; y: number },
		): void;
	}>();

	const unscheduled = computed(() =>
		sortUnscheduledNewestFirst(props.entries.filter((e) => !e.time)),
	);

	const doneUnscheduledIdList = computed(() =>
		doneUnscheduledIds(unscheduled.value),
	);

	const scheduled = computed(() =>
		props.entries
			.filter((e) => !!e.time)
			.sort((a, b) => {
				const at = a.time ? a.time.split(':').map(Number) : [99, 99];
				const bt = b.time ? b.time.split(':').map(Number) : [99, 99];
				return at[0] * 60 + at[1] - (bt[0] * 60 + bt[1]);
			}),
	);

	function groupsOf(list: RoutineEntry[]): LabelGroup<RoutineEntry>[] {
		return props.groupByLabel
			? groupEntriesByLabel(list, userLabels.value)
			: [{ key: 'all', label: null, entries: list }];
	}
	const unscheduledGroups = computed(() => groupsOf(unscheduled.value));
	const scheduledGroups = computed(() => groupsOf(scheduled.value));
</script>
