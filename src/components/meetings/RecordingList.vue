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
						<span
							class="text-xs text-ink-subtle"
							data-testid="recording-time-range"
							>{{ timeRangeLabel(item) }} ·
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
						size="sm"
						variant="ghost"
						data-testid="recording-reveal-folder"
						@click="revealFolder(item.id)"
						>{{ folderButtonLabel }}</Button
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
		<p v-if="revealError" role="alert" class="text-xs text-destructive">
			{{ revealError }}
		</p>
		<template v-if="viewing">
			<RecorderPlayer
				v-if="viewing.meta.hasAudio"
				:recording-id="viewing.meta.id"
				:duration-ms="viewing.meta.durationMs"
				:seek-request="seekRequest"
			/>
			<RecorderTranscript
				:segments="viewing.segments"
				:notes="viewing.notes"
				:meta="viewing.meta"
				:can-seek="viewing.meta.hasAudio"
				@seek="onSeek"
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
	import RecorderPlayer, {
		type SeekRequest,
	} from '@/components/meetings/RecorderPlayer.vue';
	import RecorderTranscript from '@/components/meetings/RecorderTranscript.vue';
	import RecorderInsights from '@/components/meetings/RecorderInsights.vue';
	import {
		recorderRevealFolder,
		type RecordingDetail,
		type RecordingMeta,
		type RecordingStatus,
	} from '@/utils/meetings/recorderApi';
	import {
		errorMessage,
		formatDuration,
		formatMeetingTimeRange,
		formatModelBadge,
	} from '@/utils/meetings/recorderFormat';
	import { computed, defineComponent, ref, watch, type PropType } from 'vue';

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
		components: {
			Button,
			RecorderInsights,
			RecorderPlayer,
			RecorderTranscript,
		},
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
			const revealError = ref<string | null>(null);
			const seekRequest = ref<SeekRequest | null>(null);
			let seekNonce = 0;

			const isMac =
				typeof navigator !== 'undefined' &&
				/Mac/i.test(navigator.platform || navigator.userAgent || '');
			const folderButtonLabel = computed(() =>
				t(
					isMac
						? 'meetings.recorder.showInFinder'
						: 'meetings.recorder.openFolder',
				),
			);

			const timeRangeLabel = (item: RecordingMeta) =>
				formatMeetingTimeRange(item.startedAt, item.endedAt);
			const statusLabel = (value: RecordingStatus) => t(STATUS_KEYS[value]);
			const modelBadge = (code: string | null | undefined) =>
				formatModelBadge(code, t('meetings.recorder.externalStt'));
			const canTranscribe = (item: RecordingMeta) =>
				TRANSCRIBABLE.includes(item.status) && !props.busy && !props.recording;

			const revealFolder = async (id: string) => {
				revealError.value = null;
				try {
					await recorderRevealFolder(id);
				} catch (caught) {
					revealError.value = errorMessage(caught);
				}
			};

			const onSeek = (tMs: number) => {
				seekRequest.value = { tMs, nonce: ++seekNonce };
			};

			watch(
				() => props.viewing?.meta.id,
				() => {
					seekRequest.value = null;
				},
			);

			return {
				CHIP_CLASSES,
				canTranscribe,
				emit,
				folderButtonLabel,
				formatDuration,
				modelBadge,
				onSeek,
				revealError,
				revealFolder,
				seekRequest,
				statusLabel,
				timeRangeLabel,
			};
		},
	});
</script>
