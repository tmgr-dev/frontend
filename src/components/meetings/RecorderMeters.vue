<template>
	<div class="flex flex-col gap-2">
		<div class="flex flex-wrap items-center gap-3">
			<span
				class="inline-flex items-center gap-2 rounded-full bg-red-50 px-3 py-1 text-xs font-medium text-red-700 dark:bg-red-950/50 dark:text-red-300"
			>
				<span
					class="size-2 animate-pulse rounded-full bg-red-600 dark:bg-red-400"
					aria-hidden="true"
				></span>
				{{ $t('meetings.recorder.recording') }} ·
				{{ formatDuration(status.elapsedMs) }}
			</span>
			<div
				v-for="meter in meters"
				:key="meter.key"
				class="flex items-center gap-2 text-xs text-ink-subtle"
			>
				<span class="w-12">{{ $t(meter.labelKey) }}</span>
				<div class="h-1.5 w-24 overflow-hidden rounded-full bg-surface-sunken">
					<div
						class="h-full transition-[width]"
						:class="meter.bar"
						:style="{ width: meterWidth(meter.level) }"
					></div>
				</div>
			</div>
		</div>
		<p
			v-if="status.systemSilent && status.systemAudioSupported"
			class="rounded-md border border-amber-300 bg-amber-50 p-2 text-xs text-amber-800 dark:border-amber-700 dark:bg-amber-950/40 dark:text-amber-200"
		>
			{{ $t('meetings.recorder.systemSilent') }}
		</p>
	</div>
</template>

<script lang="ts">
	import type { RecorderStatus } from '@/utils/meetings/recorderApi';
	import { formatDuration } from '@/utils/meetings/recorderFormat';
	import { computed, defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'RecorderMeters',
		props: {
			status: {
				type: Object as PropType<RecorderStatus>,
				required: true,
			},
		},
		setup(props) {
			const meters = computed(() => [
				{
					key: 'you',
					labelKey: 'meetings.recorder.you',
					level: props.status.micLevel,
					bar: 'bg-primary dark:bg-sky-400',
				},
				{
					key: 'others',
					labelKey: 'meetings.recorder.others',
					level: props.status.systemLevel,
					bar: 'bg-emerald-600 dark:bg-emerald-400',
				},
			]);

			const meterWidth = (level: number) =>
				`${Math.round(Math.min(1, Math.max(0, level)) * 100)}%`;

			return { formatDuration, meters, meterWidth };
		},
	});
</script>
