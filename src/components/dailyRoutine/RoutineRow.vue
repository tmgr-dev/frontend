<template>
	<div
		class="relative flex items-center gap-3 overflow-hidden rounded-card border bg-surface px-3.5 py-3 shadow-tmgr-xs transition-all"
		:class="[
			selected
				? 'border-brand bg-brand-bg shadow-tmgr-md'
				: 'cursor-pointer border-line hover:border-line-strong hover:shadow-tmgr-md',
			isBeingDragged ? 'opacity-30' : '',
		]"
		@click="onClick"
		@pointerdown="onPointerDown($event, entry)"
		@contextmenu.prevent="
			$emit('context', { entry, x: $event.clientX, y: $event.clientY })
		"
	>
		<span
			class="absolute top-0 bottom-0 left-0 w-[3px]"
			:style="{ background: color }"
		/>

		<button
			type="button"
			data-tour="routines.instance"
			:aria-label="$t('dailyRoutine.markDoneAria', { title: entry.title })"
			:aria-pressed="!!entry.completed"
			class="flex h-7 w-7 shrink-0 items-center justify-center rounded-pill border transition-colors"
			:class="
				entry.completed
					? 'border-status-done bg-status-done text-white'
					: [
							selected ? 'border-brand' : 'border-ink-muted',
							'text-ink-subtle hover:border-status-done hover:text-status-done',
						]
			"
			@click.stop="$emit('toggle', entry)"
		>
			<DRIcon
				v-if="entry.completed"
				name="check"
				:size="13"
				stroke="#fff"
				:sw="2.4"
			/>
		</button>

		<div
			role="button"
			tabindex="0"
			class="-m-1 flex min-w-0 flex-1 flex-col rounded-md p-1 text-left"
			@keydown.enter.self="onActivate"
			@keydown.space.self.prevent="onActivate"
		>
			<span
				class="block truncate text-sm leading-snug"
				:class="entry.completed ? 'text-ink-subtle line-through' : 'text-ink'"
			>
				{{ entry.title }}
			</span>
			<span
				v-if="
					entry.time ||
					entry.frequency !== 'NONE' ||
					timeMeta ||
					entry.comments_count
				"
				class="mt-1 flex items-center gap-2.5 text-2xs text-ink-subtle"
			>
				<span v-if="entry.time" class="inline-flex items-center gap-1">
					<DRIcon name="clock" :size="10" stroke="currentColor" />
					{{ entry.time }}
				</span>
				<span
					v-if="entry.frequency !== 'NONE'"
					class="inline-flex items-center gap-1"
				>
					<DRIcon name="repeat" :size="10" stroke="currentColor" />
					{{ frequencyLabel }}
				</span>
				<CommentCountBadge :count="entry.comments_count ?? 0" />
				<span
					v-if="labels.length"
					class="inline-flex items-center gap-1.5 text-[10px] font-semibold tracking-wide uppercase"
				>
					<span :style="{ color }">{{ labels[0].name }}</span>
					<LabelDots :labels="labels" />
				</span>
				<span
					v-if="timeMeta"
					class="ml-auto shrink-0 text-[10px] text-ink-subtle"
				>
					{{ timeMeta }}
				</span>
			</span>
		</div>

		<button
			type="button"
			class="flex h-8 w-8 shrink-0 items-center justify-center rounded-pill transition-colors hover:bg-surface-hover hover:text-brand"
			:class="selected ? 'text-brand' : 'text-ink-muted'"
			:title="$t('dailyRoutine.routineRow.moreTitle')"
			:aria-label="$t('dailyRoutine.routineRow.more')"
			@click.stop="
				$emit('context', { entry, x: $event.clientX, y: $event.clientY })
			"
		>
			<DRIcon name="pencil" :size="13" stroke="currentColor" />
		</button>
	</div>
</template>

<script setup lang="ts">
	import { useNowMs } from '@/composable/useNowMs';
	import { useRoutineDrag } from '@/composable/useRoutineDrag';
	import type { RoutineEntry } from '@/types/dailyRoutine';
	import { entryRecurrenceLabel } from '@/utils/dailyRoutines/recurrenceLabel';
	import {
		formatRelativeTime,
		isSameTimestamp,
	} from '@/utils/dailyRoutines/relativeTime';
	import { t } from '@/i18n';
	import { useRoutineLabels } from '@/composable/useRoutineLabels';
	import { computed } from 'vue';
	import CommentCountBadge from './CommentCountBadge.vue';
	import DRIcon from './DRIcon.vue';
	import LabelDots from './LabelDots.vue';

	const props = defineProps<{
		entry: RoutineEntry;
		selected?: boolean;
	}>();

	const { labelsOf, colorOf } = useRoutineLabels();
	const labels = computed(() => labelsOf(props.entry));
	const color = computed(() => colorOf(props.entry));

	const nowMs = useNowMs();
	const timeMeta = computed(() => {
		const created = formatRelativeTime(props.entry.created_at, nowMs.value);
		if (!created) return '';
		if (isSameTimestamp(props.entry.created_at, props.entry.updated_at)) {
			return t('dailyRoutine.routineRow.created', { created });
		}
		const updated = formatRelativeTime(props.entry.updated_at, nowMs.value);
		return updated
			? t('dailyRoutine.routineRow.createdUpdated', { created, updated })
			: t('dailyRoutine.routineRow.created', { created });
	});

	const emit = defineEmits<{
		(e: 'toggle', entry: RoutineEntry): void;
		(e: 'edit', entry: RoutineEntry): void;
		(e: 'delete', entry: RoutineEntry): void;
		(e: 'select', entry: RoutineEntry): void;
		(e: 'archive', entry: RoutineEntry): void;
		(
			e: 'context',
			payload: { entry: RoutineEntry; x: number; y: number },
		): void;
	}>();

	const frequencyLabel = computed(() => entryRecurrenceLabel(props.entry));

	const { active, onPointerDown } = useRoutineDrag();
	const isBeingDragged = computed(
		() =>
			active.value &&
			active.value.task_id === props.entry.task_id &&
			active.value.date === props.entry.date,
	);

	function onClick() {
		if (active.value) return;
		emit('select', props.entry);
	}

	function onActivate() {
		emit('select', props.entry);
	}
</script>
