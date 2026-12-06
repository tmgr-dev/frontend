<template>
	<div
		id="recorder-insights"
		class="flex flex-col gap-3 rounded-card border border-line bg-surface p-3"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<h3 class="text-sm font-semibold text-ink">
				{{ $t('meetings.recorder.insights.title') }}
			</h3>
			<div class="flex flex-wrap gap-2">
				<Button v-if="insights" size="sm" variant="outline" @click="copy">{{
					copied
						? $t('meetings.recorder.copied')
						: $t('meetings.recorder.insights.copy')
				}}</Button>
				<Button
					v-if="insights && insights.actionItems.length"
					size="sm"
					variant="outline"
					@click="sendActions"
					>{{ $t('meetings.recorder.insights.sendActions') }}</Button
				>
			</div>
		</div>

		<p
			v-if="insights && stale"
			role="status"
			class="rounded-md border border-amber-300 bg-amber-50 p-2 text-sm text-amber-800 dark:border-amber-700 dark:bg-amber-950/40 dark:text-amber-200"
		>
			{{ $t('meetings.recorder.insights.stale') }}
		</p>

		<p v-if="llmMessage" class="text-sm text-ink-subtle">{{ llmMessage }}</p>

		<label v-if="needsConfirm" class="flex items-start gap-2 text-sm text-ink">
			<input v-model="confirmed" type="checkbox" class="mt-1" />
			<span>{{
				$t('meetings.recorder.insights.confirmRemote', { host: remoteHost })
			}}</span>
		</label>

		<div v-if="!processing" class="flex flex-wrap items-center gap-2">
			<Button size="sm" :disabled="!canProcess" @click="start">{{
				insights
					? $t('meetings.recorder.insights.reprocess')
					: $t('meetings.recorder.insights.process')
			}}</Button>
		</div>
		<div v-else class="flex flex-col gap-2 text-sm text-ink">
			<p>{{ progressLabel }}</p>
			<div
				role="progressbar"
				aria-valuemin="0"
				aria-valuemax="100"
				:aria-valuenow="percent"
				class="h-2 w-full overflow-hidden rounded-full bg-surface-hover"
			>
				<div
					class="h-full bg-primary transition-[width] dark:bg-sky-400"
					:style="{ width: `${percent}%` }"
				></div>
			</div>
			<div>
				<Button size="sm" variant="outline" @click="cancelProcess">{{
					$t('meetings.recorder.cancel')
				}}</Button>
			</div>
		</div>

		<p v-if="error" role="alert" class="text-sm text-destructive">
			{{ error }}
		</p>

		<div v-if="insights" class="flex flex-col gap-3 text-sm text-ink">
			<section>
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.summary') }}
				</h4>
				<p class="whitespace-pre-wrap">{{ insights.summary }}</p>
			</section>
			<section v-if="insights.decisions.length">
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.decisions') }}
				</h4>
				<ul class="list-disc pl-5">
					<li v-for="(item, index) in insights.decisions" :key="index">
						{{ item }}
					</li>
				</ul>
			</section>
			<section v-if="insights.actionItems.length">
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.actionItems') }}
				</h4>
				<ul class="list-disc pl-5">
					<li v-for="(item, index) in insights.actionItems" :key="index">
						<span v-if="item.startMs !== null" class="font-mono text-xs"
							>[{{ formatDuration(item.startMs) }}]</span
						>
						<span v-if="item.owner" class="font-medium">
							{{ item.owner }}:</span
						>
						{{ item.text }}
					</li>
				</ul>
			</section>
			<section v-if="insights.openQuestions.length">
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.openQuestions') }}
				</h4>
				<ul class="list-disc pl-5">
					<li v-for="(item, index) in insights.openQuestions" :key="index">
						{{ item }}
					</li>
				</ul>
			</section>
			<section v-if="insights.noteSections.length">
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.noteSections') }}
				</h4>
				<ul class="list-disc pl-5">
					<li v-for="(item, index) in insights.noteSections" :key="index">
						<span class="font-mono text-xs"
							>[{{ formatDuration(item.tMs) }}]</span
						>
						<span class="font-medium"> {{ item.tag }}:</span>
						{{ item.text }}
					</li>
				</ul>
			</section>
		</div>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import {
		listenProcess,
		recorderLlmStatus,
		recorderProcess,
		recorderProcessCancel,
		type LlmStatus,
		type ProcessProgress,
		type RecorderInsights,
		type RecordingDetail,
	} from '@/utils/meetings/recorderApi';
	import {
		actionItemsDraft,
		copyToClipboard,
		errorMessage,
		formatDuration,
		insightsToText,
		type ImportDraft,
	} from '@/utils/meetings/recorderFormat';
	import {
		computed,
		defineComponent,
		onMounted,
		onUnmounted,
		ref,
		type PropType,
	} from 'vue';

	const LLM_MESSAGES: Record<string, string> = {
		notConfigured: 'meetings.recorder.insights.notConfigured',
		notInstalled: 'meetings.recorder.insights.notInstalled',
		starting: 'meetings.recorder.insights.starting',
	};

	export default defineComponent({
		name: 'RecorderInsights',
		components: { Button },
		props: {
			detail: {
				type: Object as PropType<RecordingDetail>,
				required: true,
			},
			blocked: { type: Boolean, default: false },
		},
		emits: ['import', 'processed'],
		setup(props, { emit }) {
			const llm = ref<LlmStatus | null>(null);
			const confirmed = ref(false);
			const processing = ref(false);
			const progress = ref<ProcessProgress | null>(null);
			const error = ref<string | null>(null);
			const copied = ref(false);
			let unlisten: Promise<(() => void) | null> = Promise.resolve(null);

			const insights = computed<RecorderInsights | null>(
				() => props.detail.insights,
			);
			const stale = computed(() => props.detail.insightsStale);
			const remoteHost = computed(() => llm.value?.remoteHost ?? '');
			const needsConfirm = computed(
				() => llm.value?.state === 'remote' && !!remoteHost.value,
			);
			const llmMessage = computed(() => {
				const key = llm.value ? LLM_MESSAGES[llm.value.state] : undefined;
				return key ? t(key) : '';
			});
			const canProcess = computed(() => {
				const state = llm.value?.state;
				const usable =
					state === 'ready' ||
					state === 'starting' ||
					(state === 'remote' && confirmed.value);
				return usable && !props.blocked && !processing.value;
			});
			const percent = computed(() => {
				const current = progress.value;
				if (!current || current.total <= 0) return 0;
				return Math.min(100, Math.round((current.done / current.total) * 100));
			});
			const progressLabel = computed(() =>
				progress.value?.phase === 'reducing'
					? t('meetings.recorder.insights.combining')
					: progress.value?.phase === 'mapping'
						? t('meetings.recorder.insights.reading', {
								percent: percent.value,
							})
						: t('meetings.recorder.insights.preparing'),
			);

			const refreshLlm = async () => {
				try {
					llm.value = await recorderLlmStatus();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const onProgress = (payload: ProcessProgress) => {
				if (payload.id !== props.detail.meta.id) return;
				if (payload.phase === 'done') {
					processing.value = false;
					progress.value = null;
					emit('processed');
					return;
				}
				if (payload.phase === 'cancelled') {
					processing.value = false;
					progress.value = null;
					return;
				}
				if (payload.phase === 'failed') {
					processing.value = false;
					progress.value = null;
					error.value = payload.error ?? t('meetings.recorder.insights.failed');
					return;
				}
				progress.value = payload;
			};

			const start = async () => {
				error.value = null;
				processing.value = true;
				progress.value = null;
				try {
					await recorderProcess(
						props.detail.meta.id,
						needsConfirm.value && confirmed.value ? remoteHost.value : null,
					);
				} catch (caught) {
					processing.value = false;
					error.value = errorMessage(caught);
				}
			};

			const cancelProcess = async () => {
				try {
					await recorderProcessCancel();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const copy = async () => {
				if (!insights.value) return;
				copied.value = await copyToClipboard(insightsToText(insights.value));
			};

			const sendActions = () => {
				if (!insights.value) return;
				const draft: ImportDraft = actionItemsDraft(
					props.detail.meta,
					insights.value.actionItems,
				);
				emit('import', draft);
			};

			onMounted(() => {
				unlisten = listenProcess(onProgress).catch(() => null);
				void refreshLlm();
			});

			onUnmounted(() => {
				void unlisten.then((stop) => stop?.());
			});

			return {
				canProcess,
				cancelProcess,
				confirmed,
				copied,
				copy,
				error,
				formatDuration,
				insights,
				llmMessage,
				needsConfirm,
				percent,
				processing,
				progressLabel,
				remoteHost,
				sendActions,
				stale,
				start,
			};
		},
	});
</script>
