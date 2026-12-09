<template>
	<div
		class="flex flex-1 flex-col overflow-hidden rounded-card border border-line bg-surface"
	>
		<div
			class="grid border-b border-line"
			:style="{ gridTemplateColumns: 'repeat(7, 1fr)' }"
		>
			<div
				v-for="(d, i) in dowLabels"
				:key="i"
				class="py-2 text-center text-[10px] font-bold tracking-wider text-ink-subtle"
				:class="i === 0 ? '' : 'border-l border-line'"
			>
				{{ d }}
			</div>
		</div>
		<div
			class="grid flex-1"
			:style="{
				gridTemplateColumns: 'repeat(7, 1fr)',
				gridTemplateRows: 'repeat(6, minmax(110px, 1fr))',
			}"
		>
			<div
				v-for="(d, i) in days"
				:key="i"
				class="flex min-h-0 cursor-pointer flex-col gap-0.5 overflow-hidden p-1.5 transition-colors"
				:class="[
					i % 7 === 0 ? '' : 'border-l border-line',
					i < 7 ? '' : 'border-t border-line',
					hoverKey === `day:${fmtIso(d)}`
						? 'bg-brand/15 ring-1 ring-brand/40 ring-inset'
						: '',
				]"
				:style="cellStyle(d)"
				data-dr-drop
				data-dr-kind="day-cell"
				:data-dr-date="fmtIso(d)"
				@click="onCellClick($event, d)"
			>
				<div
					class="flex items-center justify-end text-xs tabular-nums"
					:style="dayLabelStyle(d)"
				>
					<button
						v-if="isSameDay(d, today)"
						type="button"
						class="inline-flex h-5 w-5 items-center justify-center rounded-pill bg-brand text-[10px] font-bold text-on-accent hover:opacity-80"
						@click.stop="$emit('select-day', d)"
					>
						{{ d.getDate() }}
					</button>
					<button
						v-else
						type="button"
						class="rounded-sm px-1 hover:bg-surface-hover hover:underline"
						@click.stop="$emit('select-day', d)"
					>
						{{ d.getDate() }}
					</button>
				</div>
				<div
					v-for="e in byDay[i].slice(0, maxChips)"
					:key="e.task_id + '-' + e.date"
					class="flex cursor-pointer items-center gap-1 truncate rounded-sm px-1.5 py-0.5 text-[10px] text-ink dark:text-white"
					:style="{
						background: hexAlpha(colorOf(e), 0.2),
						borderLeft: `2px solid ${colorOf(e)}`,
						opacity: e.completed ? 0.55 : 1,
						textDecoration: e.completed ? 'line-through' : 'none',
					}"
					:title="e.title"
					@click.stop="$emit('toggle', e)"
					@contextmenu.prevent.stop="
						$emit('context', { entry: e, x: $event.clientX, y: $event.clientY })
					"
				>
					<span
						v-if="e.time"
						class="text-[10px] text-ink-subtle tabular-nums dark:text-white/60"
						>{{ e.time }}</span
					>
					<span class="truncate">{{ e.title }}</span>
					<CommentCountBadge :count="e.comments_count ?? 0" />
					<LabelDots :labels="labelsOf(e)" />
				</div>
				<div
					v-if="byDay[i].length > maxChips"
					class="px-1.5 text-[10px] text-ink-subtle"
				>
					{{ $t('dailyRoutine.more', { n: byDay[i].length - maxChips }) }}
				</div>
			</div>
		</div>
	</div>
</template>

<script setup lang="ts">
	import CommentCountBadge from '../CommentCountBadge.vue';
	import LabelDots from '../LabelDots.vue';
	import { useRoutineDrag } from '@/composable/useRoutineDrag';
	import { useRoutineLabels } from '@/composable/useRoutineLabels';
	import type { RoutineEntry } from '@/types/dailyRoutine';
	import { hexAlpha } from '@/utils/dailyRoutines/categoryMap';
	import {
		addDays,
		isSameDay,
		startOfMonth,
		startOfWeek,
	} from '@/utils/dailyRoutines/dateHelpers';
	import { indexEntriesByDate } from '@/utils/dailyRoutines/entryIndex';
	import { t } from '@/i18n';
	import { currentTimeZone, todayDateIn } from '@/utils/timezone';
	import { computed } from 'vue';

	const { hoverKey } = useRoutineDrag();
	const { labelsOf, colorOf } = useRoutineLabels();

	const today = computed(() => todayDateIn(currentTimeZone()));

	const props = defineProps<{
		entries: RoutineEntry[];
		monthDate: Date;
		isMobile?: boolean;
	}>();

	const emit = defineEmits<{
		(e: 'toggle', entry: RoutineEntry): void;
		(e: 'select-day', date: Date): void;
		(
			e: 'create',
			payload: { date: string; timeH: number; timeM: number },
		): void;
		(
			e: 'context',
			payload: { entry: RoutineEntry; x: number; y: number },
		): void;
	}>();

	function fmtIso(d: Date): string {
		const y = d.getFullYear();
		const m = String(d.getMonth() + 1).padStart(2, '0');
		const day = String(d.getDate()).padStart(2, '0');
		return `${y}-${m}-${day}`;
	}

	function onCellClick(e: MouseEvent, d: Date) {
		const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const ratio = Math.max(
			0,
			Math.min(0.999, (e.clientY - rect.top) / rect.height),
		);
		const snapped = Math.round((ratio * 24 * 60) / 30) * 30;
		const h = Math.min(23, Math.floor(snapped / 60));
		const m = snapped % 60;
		emit('create', { date: fmtIso(d), timeH: h, timeM: m });
	}

	const days = computed(() => {
		const first = startOfMonth(props.monthDate);
		const gridStart = startOfWeek(first);
		return Array.from({ length: 42 }, (_, i) => addDays(gridStart, i));
	});

	const entryIndex = computed(() => indexEntriesByDate(props.entries));
	const byDay = computed(() =>
		days.value.map((d) => {
			const iso = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(
				2,
				'0',
			)}-${String(d.getDate()).padStart(2, '0')}`;
			return entryIndex.value.get(iso) || [];
		}),
	);

	const DOW_KEYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
	const dowLabels = computed(() =>
		DOW_KEYS.map((key) =>
			t(
				props.isMobile
					? `dailyRoutine.dowLetter.${key}`
					: `dailyRoutine.dowUpper.${key}`,
			),
		),
	);

	const maxChips = computed(() => (props.isMobile ? 1 : 3));

	function cellStyle(d: Date) {
		const inMonth = d.getMonth() === props.monthDate.getMonth();
		const isToday = isSameDay(d, today.value);
		return {
			background: isToday ? 'rgba(232,133,125,.08)' : 'transparent',
			opacity: inMonth ? 1 : 0.35,
		};
	}
	function dayLabelStyle(d: Date) {
		const inMonth = d.getMonth() === props.monthDate.getMonth();
		const isToday = isSameDay(d, today.value);
		return {
			color: isToday
				? '#e8857d'
				: inMonth
					? undefined
					: 'rgba(255,255,255,.35)',
			fontWeight: isToday ? 700 : 500,
		};
	}
</script>
