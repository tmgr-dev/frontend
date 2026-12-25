<template>
	<section class="flex flex-col gap-2">
		<h3 class="text-sm font-semibold text-ink">
			{{ $t('meetings.recorder.recordings') }}
		</h3>
		<p v-if="!recordings.length" class="text-sm text-ink-subtle">
			{{ $t('meetings.recorder.empty') }}
		</p>
		<ul v-else class="flex flex-col gap-2">
			<li
				v-for="item in recordings"
				:key="item.id"
				class="flex flex-col gap-2 rounded-card border border-line bg-surface-base p-3"
			>
				<div class="flex flex-wrap items-center justify-between gap-2">
					<div class="flex flex-col">
						<span class="text-sm font-medium text-ink">{{ item.title }}</span>
						<span class="text-xs text-ink-subtle"
							>{{ dateLabel(item.startedAt) }} ·
							{{ formatDuration(item.durationMs) }}</span
						>
					</div>
					<div class="flex flex-wrap items-center gap-1.5">
						<span
							v-if="modelBadge(item.model)"
							class="rounded-full border border-line bg-surface px-2 py-0.5 text-xs text-ink-subtle"
							>{{ modelBadge(item.model) }}</span
						>
						<span
							class="rounded-full px-2 py-0.5 text-xs font-medium"
							:class="CHIP_CLASSES[item.status]"
							>{{ statusLabel(item.status) }}</span
						>
					</div>
				</div>
				<p v-if="item.error" class="text-xs text-destructive">
					{{ item.error }}
				</p>
				<div class="flex flex-wrap gap-2">
					<Button size="sm" variant="outline" @click="emit('view', item)">{{
						viewingId === item.id
							? $t('meetings.recorder.hide')
							: $t('meetings.recorder.view')
					}}</Button>
					<Button
						v-if="canTranscribe(item)"
						size="sm"
						variant="outline"
						@click="emit('transcribe', item, item.resumable)"
						>{{
							item.resumable
								? $t('meetings.recorder.resume')
								: item.status === 'failed'
									? $t('meetings.recorder.retry')
									: $t('meetings.recorder.transcribe')
						}}</Button
					>
					<Button
						v-if="item.status === 'done' && item.hasAudio"
						size="sm"
						variant="outline"
						:disabled="busy || recording"
						@click="emit('transcribe', item, false)"
						>{{ $t('meetings.recorder.retranscribe') }}</Button
					>
					<Button
						v-if="item.hasAudio"
						size="sm"
						variant="ghost"
						:disabled="busy"
						@click="emit('remove-audio', item)"
						>{{ $t('meetings.recorder.deleteAudio') }}</Button
					>
					<Button
						size="sm"
						variant="ghost"
						class="text-destructive"
						:disabled="busy"
						@click="emit('remove', item)"
						>{{ $t('meetings.recorder.delete') }}</Button
					>
				</div>
			</li>
		</ul>
		<template v-if="viewing">
			<RecorderTranscript
				:segments="viewing.segments"
				:notes="viewing.notes"
				:meta="viewing.meta"
				@import="emit('import', $event)"
			/>
			<RecorderInsights
				:detail="viewing"
				:blocked="busy || recording"
				@import="emit('import', $event)"
				@processed="emit('processed')"
			/>
		</template>
	</section>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import RecorderTranscript from '@/components/meetings/RecorderTranscript.vue';
	import RecorderInsights from '@/components/meetings/RecorderInsights.vue';
	import type {
		RecordingDetail,
		RecordingMeta,
		RecordingStatus,
	} from '@/utils/meetings/recorderApi';
	import {
		formatDuration,
		formatModelBadge,
	} from '@/utils/meetings/recorderFormat';
	import { defineComponent, type PropType } from 'vue';

	const STATUS_KEYS: Record<RecordingStatus, string> = {
		recording: 'meetings.recorder.status.recording',
		recorded: 'meetings.recorder.status.recorded',
		transcribing: 'meetings.recorder.status.transcribing',
		done: 'meetings.recorder.status.done',
		failed: 'meetings.recorder.status.failed',
		interrupted: 'meetings.recorder.status.interrupted',
	};

	const CHIP_CLASSES: Record<RecordingStatus, string> = {
		recording: 'bg-red-100 text-red-800 dark:bg-red-950/60 dark:text-red-300',
		recorded: 'bg-surface-hover text-ink dark:bg-surface-active',
		transcribing:
			'bg-amber-100 text-amber-800 dark:bg-amber-950/60 dark:text-amber-200',
		done: 'bg-emerald-100 text-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-200',
		failed: 'bg-red-100 text-red-800 dark:bg-red-950/60 dark:text-red-300',
		interrupted:
			'bg-amber-100 text-amber-800 dark:bg-amber-950/60 dark:text-amber-200',
	};

	const TRANSCRIBABLE: RecordingStatus[] = [
		'recorded',
		'failed',
		'interrupted',
	];

	export default defineComponent({
		name: 'RecordingList',
		components: { Button, RecorderInsights, RecorderTranscript },
		props: {
			recordings: {
				type: Array as PropType<RecordingMeta[]>,
				required: true,
			},
			viewing: {
				type: Object as PropType<RecordingDetail | null>,
				default: null,
			},
			viewingId: {
				type: String as PropType<string | null>,
				default: null,
			},
			busy: { type: Boolean, default: false },
			recording: { type: Boolean, default: false },
		},
		emits: [
			'view',
			'transcribe',
			'remove-audio',
			'remove',
			'import',
			'processed',
		],
		setup(props, { emit }) {
			const dateLabel = (ms: number) => new Date(ms).toLocaleString();
			const statusLabel = (value: RecordingStatus) => t(STATUS_KEYS[value]);
			const modelBadge = (code: string | null | undefined) =>
				formatModelBadge(code, t('meetings.recorder.externalStt'));
			const canTranscribe = (item: RecordingMeta) =>
				TRANSCRIBABLE.includes(item.status) && !props.busy && !props.recording;

			return {
				CHIP_CLASSES,
				canTranscribe,
				dateLabel,
				emit,
				formatDuration,
				modelBadge,
				statusLabel,
			};
		},
	});
</script>
