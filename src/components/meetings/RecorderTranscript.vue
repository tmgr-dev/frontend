<template>
	<div
		class="flex flex-col gap-2 rounded-card border border-line bg-surface p-3"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<h3 class="text-sm font-semibold text-ink">
				{{ $t('meetings.recorder.transcript') }}
			</h3>
			<Button
				v-if="segments.length"
				size="sm"
				variant="outline"
				@click="copy"
				>{{
					copied
						? $t('meetings.recorder.copied')
						: $t('meetings.recorder.copyTranscript')
				}}</Button
			>
		</div>
		<p v-if="!segments.length" class="text-sm text-ink-subtle">
			{{ $t('meetings.recorder.noSegments') }}
		</p>
		<ol v-else class="flex max-h-96 flex-col gap-1 overflow-y-auto text-sm">
			<li v-for="(segment, index) in segments" :key="index" class="flex gap-2">
				<span class="shrink-0 font-mono text-xs text-ink-subtle"
					>[{{ formatDuration(segment.startMs) }}]</span
				>
				<span
					class="shrink-0 font-medium"
					:class="
						segment.speaker === 'You'
							? 'text-primary dark:text-sky-300'
							: 'text-emerald-700 dark:text-emerald-300'
					"
					>{{
						segment.speaker === 'You'
							? $t('meetings.recorder.you')
							: $t('meetings.recorder.others')
					}}:</span
				>
				<span class="text-ink">{{ segment.text }}</span>
			</li>
		</ol>
		<p v-if="copyFailed" role="alert" class="text-xs text-destructive">
			{{ $t('meetings.recorder.copyFailed') }}
		</p>
	</div>
</template>

<script lang="ts">
	import { Button } from '@/components/ui/button';
	import {
		transcriptToText,
		formatDuration,
		copyToClipboard,
	} from '@/utils/meetings/recorderFormat';
	import type { RecorderSegment } from '@/utils/meetings/recorderApi';
	import { defineComponent, ref, type PropType } from 'vue';

	export default defineComponent({
		name: 'RecorderTranscript',
		components: { Button },
		props: {
			segments: {
				type: Array as PropType<RecorderSegment[]>,
				required: true,
			},
		},
		setup(props) {
			const copied = ref(false);
			const copyFailed = ref(false);

			const copy = async () => {
				const ok = await copyToClipboard(transcriptToText(props.segments));
				copied.value = ok;
				copyFailed.value = !ok;
			};

			return { copied, copyFailed, copy, formatDuration };
		},
	});
</script>
