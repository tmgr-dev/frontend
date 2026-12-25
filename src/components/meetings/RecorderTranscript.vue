<template>
	<div
		class="flex flex-col gap-2 rounded-card border border-line bg-surface p-3"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<div class="flex flex-wrap items-center gap-2">
				<h3 class="text-sm font-semibold text-ink">
					{{ $t('meetings.recorder.transcript') }}
				</h3>
				<span
					v-if="modelBadge"
					class="rounded-full border border-line bg-surface-base px-2 py-0.5 text-xs text-ink-subtle"
					>{{ modelBadge }}</span
				>
			</div>
			<div v-if="segments.length" class="flex flex-wrap gap-2">
				<Button size="sm" variant="outline" @click="exportAs('md')">{{
					$t('meetings.recorder.exportMd')
				}}</Button>
				<Button size="sm" variant="outline" @click="exportAs('txt')">{{
					$t('meetings.recorder.exportTxt')
				}}</Button>
				<Button size="sm" variant="outline" @click="copy">{{
					copied
						? $t('meetings.recorder.copied')
						: $t('meetings.recorder.copyTranscript')
				}}</Button>
				<Button size="sm" variant="outline" @click="sendToMeetings">{{
					$t('meetings.recorder.sendToMeetings')
				}}</Button>
			</div>
		</div>
		<p v-if="savedPath" role="status" class="text-xs break-all text-ink-subtle">
			{{ $t('meetings.recorder.saved', { path: savedPath }) }}
		</p>
		<p v-if="!segments.length" class="text-sm text-ink-subtle">
			{{ $t('meetings.recorder.noSegments') }}
		</p>
		<ol v-else class="flex max-h-96 flex-col gap-1 overflow-y-auto text-sm">
			<li v-for="(entry, index) in timeline" :key="index" class="flex gap-2">
				<button
					v-if="canSeek"
					type="button"
					class="shrink-0 cursor-pointer rounded px-0.5 font-mono text-xs text-primary underline-offset-2 hover:underline focus-visible:ring-1 focus-visible:ring-primary focus-visible:outline-none dark:text-sky-300"
					:title="
						$t('meetings.recorder.player.seekTo', {
							time: formatDuration(entry.tMs),
						})
					"
					:aria-label="
						$t('meetings.recorder.player.seekTo', {
							time: formatDuration(entry.tMs),
						})
					"
					data-testid="transcript-timestamp"
					@click="emit('seek', entry.tMs)"
				>
					[{{ formatDuration(entry.tMs) }}]
				</button>
				<span v-else class="shrink-0 font-mono text-xs text-ink-subtle"
					>[{{ formatDuration(entry.tMs) }}]</span
				>
				<template v-if="entry.kind === 'segment'">
					<span
						class="shrink-0 font-medium"
						:class="
							entry.segment.speaker === 'You'
								? 'text-primary dark:text-sky-300'
								: 'text-emerald-700 dark:text-emerald-300'
						"
						>{{
							entry.segment.speaker === 'You'
								? $t('meetings.recorder.you')
								: $t('meetings.recorder.others')
						}}:</span
					>
					<span class="text-ink">{{ entry.segment.text }}</span>
				</template>
				<template v-else>
					<span
						class="shrink-0 rounded-full bg-amber-100 px-2 text-xs font-medium text-amber-800 dark:bg-amber-950/60 dark:text-amber-200"
						>{{ entry.note.tag ?? $t('meetings.recorder.note') }}</span
					>
					<span class="text-ink italic">{{ entry.note.text }}</span>
				</template>
			</li>
		</ol>
		<p v-if="exportError" role="alert" class="text-xs text-destructive">
			{{ exportError }}
		</p>
		<p v-if="copyFailed" role="alert" class="text-xs text-destructive">
			{{ $t('meetings.recorder.copyFailed') }}
		</p>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import {
		transcriptToText,
		formatDuration,
		formatModelBadge,
		copyToClipboard,
		errorMessage,
		importDraft,
		mergeTimeline,
	} from '@/utils/meetings/recorderFormat';
	import {
		recorderExport,
		type ExportKind,
		type RecorderNote,
		type RecorderSegment,
		type RecordingMeta,
	} from '@/utils/meetings/recorderApi';
	import { computed, defineComponent, ref, type PropType } from 'vue';

	export default defineComponent({
		name: 'RecorderTranscript',
		components: { Button },
		props: {
			segments: {
				type: Array as PropType<RecorderSegment[]>,
				required: true,
			},
			notes: {
				type: Array as PropType<RecorderNote[]>,
				default: () => [],
			},
			meta: {
				type: Object as PropType<RecordingMeta>,
				required: true,
			},
			canSeek: {
				type: Boolean,
				default: false,
			},
		},
		emits: ['import', 'seek'],
		setup(props, { emit }) {
			const copied = ref(false);
			const copyFailed = ref(false);
			const savedPath = ref<string | null>(null);
			const exportError = ref<string | null>(null);

			const timeline = computed(() =>
				mergeTimeline(props.segments, props.notes),
			);
			const modelBadge = computed(() =>
				formatModelBadge(props.meta.model, t('meetings.recorder.externalStt')),
			);

			const copy = async () => {
				const ok = await copyToClipboard(transcriptToText(props.segments));
				copied.value = ok;
				copyFailed.value = !ok;
			};

			const exportAs = async (kind: ExportKind) => {
				savedPath.value = null;
				exportError.value = null;
				try {
					savedPath.value = await recorderExport(props.meta.id, kind);
				} catch (caught) {
					exportError.value = errorMessage(caught);
				}
			};

			const sendToMeetings = () => {
				emit('import', importDraft(props.meta, props.segments, props.notes));
			};

			return {
				copied,
				copyFailed,
				copy,
				emit,
				exportAs,
				exportError,
				formatDuration,
				modelBadge,
				savedPath,
				sendToMeetings,
				timeline,
			};
		},
	});
</script>
