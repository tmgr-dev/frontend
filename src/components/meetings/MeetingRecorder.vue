<template>
	<div
		class="flex flex-col gap-4 rounded-card border border-line bg-surface p-4"
	>
		<div class="flex items-center gap-3">
			<Switch
				id="meeting-recorder-toggle"
				:checked="enabled"
				:disabled="toggleLocked"
				@update:checked="setEnabled"
			/>
			<Label for="meeting-recorder-toggle">{{
				$t('meetings.recorder.toggle')
			}}</Label>
		</div>

		<template v-if="enabled">
			<div
				v-if="detectedCall && !recording"
				role="status"
				class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-primary/30 bg-primary/5 p-3 text-sm text-ink"
			>
				<span>{{
					$t('meetings.recorder.callDetect.prompt', {
						app: detectedCall.appName,
					})
				}}</span>
				<div class="flex flex-wrap gap-2">
					<Button
						size="sm"
						:disabled="starting"
						@click="startDetectedCallRecording"
						>{{ $t('meetings.recorder.callDetect.start') }}</Button
					>
					<Button size="sm" variant="outline" @click="dismissDetectedCall">{{
						$t('meetings.recorder.callDetect.dismiss')
					}}</Button>
				</div>
			</div>
			<p v-if="error" role="alert" class="text-sm text-destructive">
				{{ error }}
			</p>
			<p
				v-if="status && status.trackError"
				role="alert"
				class="text-sm text-destructive"
			>
				{{ status.trackError }}
			</p>
			<p
				v-if="status && !status.supported"
				class="text-sm text-amber-800 dark:text-amber-200"
			>
				{{ $t('meetings.recorder.unsupported') }}
			</p>
			<p
				v-else-if="status && !status.modelInstalled"
				class="rounded-md border border-amber-300 bg-amber-50 p-2 text-sm text-amber-800 dark:border-amber-700 dark:bg-amber-950/40 dark:text-amber-200"
			>
				{{ $t('meetings.recorder.noModel') }}
			</p>
			<p
				v-if="status && status.supported && !status.systemAudioSupported"
				class="rounded-md border border-amber-300 bg-amber-50 p-2 text-sm text-amber-800 dark:border-amber-700 dark:bg-amber-950/40 dark:text-amber-200"
			>
				{{ $t('meetings.recorder.noSystemAudio') }}
			</p>

			<RecorderConsent v-if="!acknowledged" />

			<p class="text-xs text-ink-subtle">
				{{
					selectedModel === 'external'
						? $t('meetings.recorder.privacyExternal')
						: $t('meetings.recorder.privacy')
				}}
			</p>

			<div class="flex flex-col gap-3">
				<label class="flex items-start gap-2 text-sm text-ink">
					<input
						v-model="informed"
						type="checkbox"
						class="mt-1"
						:disabled="recording"
					/>
					<span>{{ $t('meetings.recorder.participantsInformed') }}</span>
				</label>
				<div class="flex flex-wrap items-center gap-2">
					<Input
						v-model="titleDraft"
						class="max-w-xs"
						:placeholder="$t('meetings.recorder.titlePlaceholder')"
						:disabled="recording"
					/>
					<Button
						v-if="!recording"
						:disabled="!canRecord"
						@click="startRecording"
						>{{ $t('meetings.recorder.record') }}</Button
					>
					<Button
						v-else
						variant="destructive"
						:disabled="stopping"
						@click="stopRecording"
						>{{ $t('meetings.recorder.stop') }}</Button
					>
					<Button
						size="sm"
						variant="outline"
						:disabled="recording || selfTesting"
						@click="runSelfTest"
						>{{ $t('meetings.recorder.selfTest') }}</Button
					>
				</div>
				<PreMeetingBrief
					v-if="!recording"
					:meeting-title="titleDraft"
					:can-record="canRecord"
					:recording="recording"
					@update:meeting-title="titleDraft = $event"
					@start-recording="startRecording"
				/>
				<p class="text-xs text-ink-subtle">
					{{ $t('meetings.recorder.selfTestHint') }}
				</p>
				<div
					v-if="status && status.supported && status.callDetectSupported"
					class="flex items-center gap-2"
				>
					<Switch
						id="meeting-call-detect-toggle"
						:checked="callDetectEnabled"
						@update:checked="setCallDetectEnabled"
					/>
					<Label
						for="meeting-call-detect-toggle"
						class="text-xs text-ink-subtle"
						>{{ $t('meetings.recorder.callDetect.toggle') }}</Label
					>
				</div>
				<div
					v-if="availableModels.length"
					class="flex flex-wrap items-center gap-2"
				>
					<Label for="meeting-recorder-model" class="text-xs text-ink-subtle">{{
						$t('meetings.recorder.modelLabel')
					}}</Label>
					<select
						id="meeting-recorder-model"
						v-model="selectedModel"
						:disabled="busy || recording"
						class="rounded-md border border-line bg-surface-base px-2 py-1 text-xs text-ink focus:ring-1 focus:ring-primary focus:outline-none disabled:opacity-50"
					>
						<option
							v-for="opt in availableModels"
							:key="opt.code"
							:value="opt.code"
						>
							{{
								opt.kind === 'external'
									? $t('meetings.recorder.externalStt')
									: opt.label
							}}
						</option>
					</select>
				</div>
				<div v-if="selfTest" class="flex flex-col gap-1 text-sm text-ink">
					<p>
						{{ $t('meetings.recorder.mic') }}:
						{{
							peakStatus(selfTest.micPeak) === 'ok'
								? $t('meetings.recorder.ok')
								: $t('meetings.recorder.silent')
						}}
					</p>
					<p>
						{{ $t('meetings.recorder.system') }}:
						<template v-if="!selfTest.systemSupported">{{
							$t('meetings.recorder.unsupportedSystem')
						}}</template>
						<template v-else>{{
							peakStatus(selfTest.systemPeak) === 'ok'
								? $t('meetings.recorder.ok')
								: $t('meetings.recorder.silent')
						}}</template>
					</p>
				</div>
			</div>

			<RecorderMeters v-if="recording && status" :status="status" />

			<div v-if="recording" class="flex flex-col gap-2">
				<div class="flex flex-wrap items-center gap-2">
					<Button
						size="sm"
						:variant="status?.muted ? 'destructive' : 'outline'"
						:title="$t('meetings.recorder.muteHint')"
						@click="toggleMute"
						>{{
							status?.muted
								? $t('meetings.recorder.unmute')
								: $t('meetings.recorder.mute')
						}}</Button
					>
					<span class="text-xs text-ink-subtle">{{
						$t('meetings.recorder.muteHint')
					}}</span>
				</div>
				<form
					class="flex flex-wrap items-center gap-2"
					@submit.prevent="addNote"
				>
					<Input
						v-model="noteDraft"
						class="max-w-xs"
						:placeholder="$t('meetings.recorder.notePlaceholder')"
					/>
					<button
						v-for="tag in NOTE_TAGS"
						:key="tag"
						type="button"
						class="rounded-full border px-2 py-0.5 text-xs"
						:class="
							noteTag === tag
								? 'border-primary bg-primary text-primary-foreground'
								: 'border-line text-ink'
						"
						:aria-pressed="noteTag === tag"
						@click="noteTag = noteTag === tag ? null : tag"
					>
						{{ tag }}
					</button>
					<Button size="sm" type="submit" :disabled="!noteDraft.trim()">{{
						$t('meetings.recorder.addNote')
					}}</Button>
				</form>
			</div>

			<div
				v-if="progress"
				class="flex flex-col gap-2 rounded-card border border-line bg-surface-sunken p-3 text-sm text-ink"
			>
				<p>
					{{
						progress.phase === 'preparing'
							? $t('meetings.recorder.preparing')
							: $t('meetings.recorder.transcribing', { percent })
					}}
				</p>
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
					<Button size="sm" variant="outline" @click="cancelTranscription">{{
						$t('meetings.recorder.cancel')
					}}</Button>
				</div>
			</div>

			<RecordingList
				:recordings="recordings"
				:viewing="viewing"
				:viewing-id="viewing?.meta.id ?? null"
				:busy="busy"
				:recording="recording"
				@view="toggleView"
				@transcribe="transcribe"
				@import="emit('import', $event)"
				@processed="reloadViewing"
				@remove-audio="removeAudio"
				@remove="removeRecording"
			/>
		</template>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import { Input } from '@/components/ui/input';
	import { Label } from '@/components/ui/label';
	import { Switch } from '@/components/ui/switch';
	import PreMeetingBrief from '@/components/meetings/PreMeetingBrief.vue';
	import RecordingList from '@/components/meetings/RecordingList.vue';
	import RecorderConsent from '@/components/meetings/RecorderConsent.vue';
	import RecorderMeters from '@/components/meetings/RecorderMeters.vue';
	import {
		listenCallDetected,
		listenProgress,
		recorderCallDetectDismiss,
		recorderCallDetectGet,
		recorderCallDetectSet,
		recorderCancel,
		recorderDelete,
		recorderGet,
		recorderList,
		recorderNoteAdd,
		recorderSetConsent,
		recorderSetMuted,
		recorderSelftest,
		recorderStart,
		recorderStatus,
		recorderStop,
		recorderTranscribe,
		type CallDetectedPayload,
		type NoteTag,
		type RecorderProgress,
		type RecorderStatus,
		type RecordingDetail,
		type RecordingMeta,
		type SelfTestResult,
	} from '@/utils/meetings/recorderApi';
	import { createCallSnoozeTracker } from '@/utils/meetings/callDetect';
	import { errorMessage, peakStatus } from '@/utils/meetings/recorderFormat';
	import {
		computed,
		defineComponent,
		nextTick,
		onMounted,
		onUnmounted,
		ref,
		watch,
		type PropType,
	} from 'vue';

	const ENABLED_KEY = 'tmgr.meetings.recorder.enabled.v1';
	const ACK_KEY = 'tmgr.meetings.recorder.consent.v1';
	const POLL_MS = 1000;
	const NOTE_TAGS: NoteTag[] = ['clarify', 'task', 'dig'];

	interface OpenRequest {
		id: string;
		insights: boolean;
		seq: number;
	}

	const readFlag = (key: string): boolean => {
		try {
			return localStorage.getItem(key) === '1';
		} catch {
			return false;
		}
	};

	const writeFlag = (key: string, value: boolean): void => {
		try {
			localStorage.setItem(key, value ? '1' : '0');
		} catch {
			return;
		}
	};

	export default defineComponent({
		name: 'MeetingRecorder',
		components: {
			Button,
			Input,
			Label,
			PreMeetingBrief,
			RecorderConsent,
			RecorderMeters,
			RecordingList,
			Switch,
		},
		props: {
			openRequest: {
				type: Object as PropType<OpenRequest | null>,
				default: null,
			},
		},
		emits: ['import', 'opened'],
		setup(props, { emit }) {
			const enabled = ref(readFlag(ENABLED_KEY));
			const acknowledged = ref(readFlag(ACK_KEY));
			const status = ref<RecorderStatus | null>(null);
			const recordings = ref<RecordingMeta[]>([]);
			const viewing = ref<RecordingDetail | null>(null);
			const error = ref<string | null>(null);
			const informed = ref(false);
			const titleDraft = ref('');
			const starting = ref(false);
			const stopping = ref(false);
			const selfTesting = ref(false);
			const selfTest = ref<SelfTestResult | null>(null);
			const progress = ref<RecorderProgress | null>(null);
			const activeId = ref<string | null>(null);
			const noteDraft = ref('');
			const noteTag = ref<NoteTag | null>(null);
			const selectedModel = ref('');
			const callDetectEnabled = ref(true);
			const detectedCall = ref<CallDetectedPayload | null>(null);
			const callSnooze = createCallSnoozeTracker();

			let timer: ReturnType<typeof setInterval> | null = null;
			let unlisten: Promise<(() => void) | null> = Promise.resolve(null);
			let unlistenCall: Promise<(() => void) | null> = Promise.resolve(null);
			let disposed = false;

			const availableModels = computed(
				() => status.value?.availableModels ?? [],
			);
			const recording = computed(() => status.value?.state === 'recording');
			const toggleLocked = computed(
				() =>
					starting.value || (!!status.value && status.value.state !== 'idle'),
			);
			const busy = computed(
				() => starting.value || stopping.value || !!progress.value,
			);
			const canRecord = computed(
				() =>
					!!status.value &&
					status.value.supported &&
					status.value.state === 'idle' &&
					informed.value &&
					!busy.value,
			);
			const percent = computed(() => {
				const current = progress.value;
				if (!current || current.totalMs <= 0) return 0;
				return Math.min(
					100,
					Math.round((current.doneMs / current.totalMs) * 100),
				);
			});
			const stopTimer = () => {
				if (timer !== null) {
					clearInterval(timer);
					timer = null;
				}
			};

			const refreshList = async () => {
				try {
					recordings.value = await recorderList();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const syncTimer = () => {
				if (!disposed && status.value && status.value.state !== 'idle') {
					timer ??= setInterval(refreshStatus, POLL_MS);
				} else {
					stopTimer();
				}
			};

			const refreshStatus = async () => {
				try {
					const previous = status.value?.state;
					const next = await recorderStatus();
					status.value = next;
					const models = next.availableModels ?? [];
					if (
						models.length &&
						(!selectedModel.value ||
							!models.some((m) => m.code === selectedModel.value))
					) {
						selectedModel.value = next.model ?? models[0].code;
					} else if (!models.length) {
						selectedModel.value = '';
					}
					if (
						next.state === 'transcribing' &&
						activeId.value === null &&
						next.recordingId
					) {
						activeId.value = next.recordingId;
					}
					syncTimer();
					if (previous && previous !== 'idle' && next.state === 'idle') {
						await refreshList();
					}
				} catch (caught) {
					error.value = errorMessage(caught);
					stopTimer();
				}
			};

			watch(
				() => enabled.value && (informed.value || acknowledged.value),
				(consent) => {
					void recorderSetConsent(consent).catch(() => null);
				},
				{ immediate: true },
			);

			const refreshCallDetect = async () => {
				try {
					callDetectEnabled.value = await recorderCallDetectGet();
				} catch {
					// older backend or browser-only mode
				}
			};

			const setCallDetectEnabled = async (value: boolean) => {
				callDetectEnabled.value = value;
				if (!value) detectedCall.value = null;
				try {
					callDetectEnabled.value = await recorderCallDetectSet(value);
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const onCallDetected = (payload: CallDetectedPayload) => {
				if (!callDetectEnabled.value || recording.value) return;
				if (callSnooze.isSnoozed(payload.callId)) return;
				detectedCall.value = payload;
			};

			const dismissDetectedCall = async () => {
				const current = detectedCall.value;
				detectedCall.value = null;
				if (!current) return;
				callSnooze.snooze(current.callId);
				await recorderCallDetectDismiss(current.callId).catch(() => null);
			};

			const startDetectedCallRecording = async () => {
				const current = detectedCall.value;
				if (!current) return;
				if (!informed.value) informed.value = true;
				if (!titleDraft.value.trim()) {
					titleDraft.value = `${current.appName} — ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
				}
				const ok = await startRecording();
				if (ok) {
					detectedCall.value = null;
					callSnooze.snooze(current.callId);
					void recorderCallDetectDismiss(current.callId).catch(() => null);
				}
			};

			const refreshAll = async () => {
				await Promise.all([
					refreshStatus(),
					refreshList(),
					refreshCallDetect(),
				]);
			};

			const setEnabled = (value: boolean) => {
				enabled.value = value;
				writeFlag(ENABLED_KEY, value);
				if (value) {
					void refreshAll();
				} else {
					stopTimer();
				}
			};

			const onProgress = (payload: RecorderProgress) => {
				if (payload.id !== activeId.value) return;
				if (payload.phase === 'done' || payload.phase === 'cancelled') {
					progress.value = null;
					activeId.value = null;
					void refreshList();
					if (
						payload.phase === 'done' &&
						viewing.value?.meta.id === payload.id
					) {
						void reloadViewing();
					}
					return;
				}
				if (payload.phase === 'failed') {
					progress.value = null;
					activeId.value = null;
					error.value =
						payload.error ?? t('meetings.recorder.transcribeFailed');
					void refreshList();
					return;
				}
				progress.value = payload;
			};

			const transcribe = async (item: RecordingMeta, resume = false) => {
				error.value = null;
				activeId.value = item.id;
				progress.value = {
					id: item.id,
					phase: 'preparing',
					doneMs: 0,
					totalMs: 0,
				};
				try {
					await recorderTranscribe(
						item.id,
						resume,
						selectedModel.value || undefined,
					);
				} catch (caught) {
					if (activeId.value === item.id) {
						activeId.value = null;
						progress.value = null;
					}
					error.value = errorMessage(caught);
				}
				await refreshStatus();
			};

			const cancelTranscription = async () => {
				try {
					await recorderCancel();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const startRecording = async (): Promise<boolean> => {
				error.value = null;
				starting.value = true;
				try {
					const title =
						titleDraft.value.trim() ||
						t('meetings.recorder.defaultTitle', {
							date: new Date().toLocaleString(),
						});
					await recorderStart(title);
					if (!acknowledged.value) {
						acknowledged.value = true;
						writeFlag(ACK_KEY, true);
					}
					await refreshStatus();
					return true;
				} catch (caught) {
					error.value = errorMessage(caught);
					return false;
				} finally {
					starting.value = false;
				}
			};

			const stopRecording = async () => {
				error.value = null;
				stopping.value = true;
				try {
					const meta = await recorderStop();
					titleDraft.value = '';
					stopping.value = false;
					await transcribe(meta);
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					stopping.value = false;
					await refreshStatus();
				}
			};

			const toggleView = async (item: RecordingMeta) => {
				if (viewing.value?.meta.id === item.id) {
					viewing.value = null;
					return;
				}
				error.value = null;
				try {
					viewing.value = await recorderGet(item.id);
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const reloadViewing = async () => {
				const id = viewing.value?.meta.id;
				if (!id) return;
				try {
					viewing.value = await recorderGet(id);
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const toggleMute = async () => {
				error.value = null;
				try {
					await recorderSetMuted(!status.value?.muted);
					await refreshStatus();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const addNote = async () => {
				const text = noteDraft.value.trim();
				if (!text) return;
				error.value = null;
				try {
					await recorderNoteAdd(text, noteTag.value);
					noteDraft.value = '';
					noteTag.value = null;
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const openRecording = async (request: OpenRequest) => {
				if (!enabled.value) setEnabled(true);
				await refreshList();
				error.value = null;
				try {
					viewing.value = await recorderGet(request.id);
				} catch (caught) {
					error.value = errorMessage(caught);
					return;
				}
				if (request.insights) {
					await nextTick();
					document
						.getElementById('recorder-insights')
						?.scrollIntoView?.({ behavior: 'smooth', block: 'start' });
				}
			};

			watch(
				() => props.openRequest,
				(request) => {
					if (!request) return;
					emit('opened');
					void openRecording(request);
				},
				{ immediate: true },
			);

			const removeAudio = async (item: RecordingMeta) => {
				error.value = null;
				try {
					await recorderDelete(item.id, true);
					await refreshList();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const removeRecording = async (item: RecordingMeta) => {
				if (!window.confirm(t('meetings.recorder.deleteConfirm'))) return;
				error.value = null;
				try {
					await recorderDelete(item.id, false);
					if (viewing.value?.meta.id === item.id) viewing.value = null;
					await refreshList();
				} catch (caught) {
					error.value = errorMessage(caught);
				}
			};

			const runSelfTest = async () => {
				error.value = null;
				selfTesting.value = true;
				try {
					selfTest.value = await recorderSelftest();
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					selfTesting.value = false;
				}
			};

			onMounted(() => {
				unlisten = listenProgress(onProgress).catch(() => null);
				unlistenCall = listenCallDetected(onCallDetected).catch(() => null);
				if (enabled.value) void refreshAll();
			});

			onUnmounted(() => {
				disposed = true;
				stopTimer();
				void unlisten.then((stop) => stop?.());
				void unlistenCall.then((stop) => stop?.());
			});

			return {
				NOTE_TAGS,
				addNote,
				callDetectEnabled,
				detectedCall,
				dismissDetectedCall,
				emit,
				noteDraft,
				noteTag,
				reloadViewing,
				setCallDetectEnabled,
				startDetectedCallRecording,
				starting,
				toggleMute,
				acknowledged,
				availableModels,
				busy,
				canRecord,
				cancelTranscription,
				enabled,
				error,
				informed,
				peakStatus,
				percent,
				progress,
				recording,
				recordings,
				removeAudio,
				removeRecording,
				runSelfTest,
				selectedModel,
				selfTest,
				selfTesting,
				setEnabled,
				startRecording,
				status,
				stopRecording,
				stopping,
				titleDraft,
				toggleLocked,
				toggleView,
				transcribe,
				viewing,
			};
		},
	});
</script>
