<template>
	<div
		class="flex flex-col gap-2 rounded-card border border-line bg-surface p-3"
		data-testid="recorder-player"
	>
		<div class="flex flex-wrap items-center gap-2">
			<Button
				size="sm"
				variant="outline"
				:disabled="loading || !audioUrl"
				:aria-label="
					playing
						? $t('meetings.recorder.player.pause')
						: $t('meetings.recorder.player.play')
				"
				data-testid="recorder-player-toggle"
				@click="togglePlay"
			>
				{{
					playing
						? $t('meetings.recorder.player.pause')
						: $t('meetings.recorder.player.play')
				}}
			</Button>

			<span
				class="shrink-0 font-mono text-xs text-ink-subtle tabular-nums"
				data-testid="recorder-player-time"
			>
				{{ formatDuration(currentSec * 1000) }} /
				{{ formatDuration(effectiveDurationSec * 1000) }}
			</span>

			<input
				type="range"
				class="h-1.5 min-w-[8rem] flex-1 cursor-pointer accent-primary"
				min="0"
				:max="effectiveDurationSec"
				step="0.1"
				:value="currentSec"
				:disabled="loading || !audioUrl || effectiveDurationSec <= 0"
				:aria-label="$t('meetings.recorder.player.seek')"
				data-testid="recorder-player-slider"
				@input="onScrub"
			/>

			<Button
				size="sm"
				variant="ghost"
				class="shrink-0 font-mono text-xs"
				:disabled="loading || !audioUrl"
				:aria-label="$t('meetings.recorder.player.speed', { rate: speedLabel })"
				data-testid="recorder-player-speed"
				@click="cycleSpeed"
			>
				{{ speedLabel }}×
			</Button>
		</div>

		<p
			v-if="loading"
			role="status"
			class="text-xs text-ink-subtle"
			data-testid="recorder-player-loading"
		>
			{{ $t('meetings.recorder.player.loading') }}
		</p>

		<div
			v-if="error"
			role="alert"
			class="flex flex-wrap items-center gap-2 text-xs text-destructive"
			data-testid="recorder-player-error"
		>
			<span>{{ error }}</span>
			<Button size="sm" variant="outline" @click="loadAudio">{{
				$t('meetings.recorder.player.retry')
			}}</Button>
		</div>

		<audio
			ref="audioEl"
			class="hidden"
			preload="metadata"
			:src="audioUrl ?? undefined"
			@loadedmetadata="onLoadedMetadata"
			@timeupdate="onTimeUpdate"
			@play="onPlay"
			@pause="onPause"
			@ended="onEnded"
			@error="onAudioError"
		/>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import {
		recorderAudioUrl,
		recorderPrepareAudio,
	} from '@/utils/meetings/recorderApi';
	import {
		errorMessage,
		formatDuration,
	} from '@/utils/meetings/recorderFormat';
	import {
		computed,
		defineComponent,
		nextTick,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
		type PropType,
	} from 'vue';

	export interface SeekRequest {
		tMs: number;
		nonce: number;
	}

	const SPEEDS = [1, 1.25, 1.5, 2] as const;

	export default defineComponent({
		name: 'RecorderPlayer',
		components: { Button },
		props: {
			recordingId: {
				type: String,
				required: true,
			},
			durationMs: {
				type: Number,
				default: 0,
			},
			seekRequest: {
				type: Object as PropType<SeekRequest | null>,
				default: null,
			},
		},
		setup(props) {
			const audioEl = ref<HTMLAudioElement | null>(null);
			const audioUrl = ref<string | null>(null);
			const loading = ref(false);
			const error = ref<string | null>(null);
			const playing = ref(false);
			const currentSec = ref(0);
			const loadedDurationSec = ref(0);
			const preparedDurationSec = ref(0);
			const speedIndex = ref(0);
			const pendingSeekSec = ref<number | null>(null);
			let loadGen = 0;

			const playbackRate = computed(() => SPEEDS[speedIndex.value]);
			const speedLabel = computed(() => String(playbackRate.value));
			const effectiveDurationSec = computed(() => {
				if (loadedDurationSec.value > 0) return loadedDurationSec.value;
				if (preparedDurationSec.value > 0) return preparedDurationSec.value;
				return Math.max(0, props.durationMs / 1000);
			});

			const releaseAudio = () => {
				const el = audioEl.value;
				if (el) {
					el.pause();
					el.removeAttribute('src');
					try {
						el.load();
					} catch {
						// jsdom does not implement HTMLMediaElement.prototype.load
					}
				}
				audioUrl.value = null;
				playing.value = false;
				currentSec.value = 0;
				loadedDurationSec.value = 0;
				preparedDurationSec.value = 0;
			};

			const applyPlaybackRate = () => {
				if (audioEl.value) {
					audioEl.value.playbackRate = playbackRate.value;
				}
			};

			const startPlayback = async () => {
				const el = audioEl.value;
				if (!el) return;
				applyPlaybackRate();
				try {
					await el.play();
				} catch (caught) {
					error.value =
						errorMessage(caught) || t('meetings.recorder.player.error');
				}
			};

			const applySeekAndPlay = async (targetSec: number) => {
				const el = audioEl.value;
				if (!el || !audioUrl.value) {
					pendingSeekSec.value = targetSec;
					return;
				}
				const maxSec = effectiveDurationSec.value;
				const clamped =
					maxSec > 0
						? Math.min(Math.max(0, targetSec), maxSec)
						: Math.max(0, targetSec);
				try {
					el.currentTime = clamped;
				} catch {
					pendingSeekSec.value = clamped;
					return;
				}
				currentSec.value = clamped;
				pendingSeekSec.value = null;
				await startPlayback();
			};

			const loadAudio = async () => {
				const gen = ++loadGen;
				releaseAudio();
				loading.value = true;
				error.value = null;
				try {
					const prepared = await recorderPrepareAudio(props.recordingId);
					if (gen !== loadGen) return;
					preparedDurationSec.value = Math.max(0, prepared.durationMs / 1000);
					const url = await recorderAudioUrl(prepared);
					if (gen !== loadGen) return;
					audioUrl.value = url;
					await nextTick();
					applyPlaybackRate();
				} catch (caught) {
					if (gen !== loadGen) return;
					error.value =
						errorMessage(caught) || t('meetings.recorder.player.error');
				} finally {
					if (gen === loadGen) {
						loading.value = false;
					}
				}
			};

			const togglePlay = async () => {
				const el = audioEl.value;
				if (!el || !audioUrl.value) return;
				if (playing.value) {
					el.pause();
				} else {
					await startPlayback();
				}
			};

			const onScrub = (event: Event) => {
				const input = event.target as HTMLInputElement;
				const nextSec = Number(input.value);
				if (!Number.isFinite(nextSec)) return;
				currentSec.value = nextSec;
				if (audioEl.value) {
					audioEl.value.currentTime = nextSec;
				}
			};

			const cycleSpeed = () => {
				speedIndex.value = (speedIndex.value + 1) % SPEEDS.length;
				applyPlaybackRate();
			};

			const onLoadedMetadata = () => {
				const el = audioEl.value;
				if (!el) return;
				if (Number.isFinite(el.duration) && el.duration > 0) {
					loadedDurationSec.value = el.duration;
				}
				applyPlaybackRate();
				if (pendingSeekSec.value !== null) {
					const target = pendingSeekSec.value;
					pendingSeekSec.value = null;
					void applySeekAndPlay(target);
				}
			};

			const onTimeUpdate = () => {
				if (audioEl.value && Number.isFinite(audioEl.value.currentTime)) {
					currentSec.value = audioEl.value.currentTime;
				}
			};

			const onPlay = () => {
				playing.value = true;
			};

			const onPause = () => {
				playing.value = false;
			};

			const onEnded = () => {
				playing.value = false;
			};

			const onAudioError = () => {
				if (!audioUrl.value) return;
				playing.value = false;
				error.value = t('meetings.recorder.player.error');
			};

			watch(
				() => props.recordingId,
				() => {
					pendingSeekSec.value = null;
					void loadAudio();
				},
			);

			watch(
				() => props.seekRequest,
				(req) => {
					if (!req) return;
					const targetSec = Math.max(0, req.tMs / 1000);
					if (error.value && !audioUrl.value) {
						pendingSeekSec.value = targetSec;
						void loadAudio();
						return;
					}
					const el = audioEl.value;
					if (!audioUrl.value || !el || el.readyState < 1) {
						pendingSeekSec.value = targetSec;
						if (audioUrl.value && el) {
							void applySeekAndPlay(targetSec);
						}
						return;
					}
					void applySeekAndPlay(targetSec);
				},
			);

			onMounted(() => {
				void loadAudio();
			});

			onBeforeUnmount(() => {
				loadGen++;
				pendingSeekSec.value = null;
				releaseAudio();
			});

			return {
				audioEl,
				audioUrl,
				currentSec,
				cycleSpeed,
				effectiveDurationSec,
				error,
				formatDuration,
				loadAudio,
				loading,
				onAudioError,
				onEnded,
				onLoadedMetadata,
				onPause,
				onPlay,
				onScrub,
				onTimeUpdate,
				playing,
				speedLabel,
				togglePlay,
			};
		},
	});
</script>
