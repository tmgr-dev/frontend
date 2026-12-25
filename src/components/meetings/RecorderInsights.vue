<template>
	<div
		id="recorder-insights"
		class="flex flex-col gap-3 rounded-card border border-line bg-surface p-3"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<h3 class="text-sm font-semibold text-ink">
				{{ $t('meetings.recorder.insights.title') }}
			</h3>
			<div v-if="insights" class="flex flex-wrap items-center gap-2">
				<Button
					size="sm"
					variant="outline"
					data-testid="insights-save-page-toggle"
					:disabled="savingPage"
					@click="togglePagePicker"
					>{{
						savedPage
							? $t('meetings.recorder.insights.updatePage')
							: $t('meetings.recorder.insights.saveToPage')
					}}</Button
				>
				<Button
					size="sm"
					variant="outline"
					data-testid="insights-send-digest"
					:disabled="sendingDigest"
					@click="sendDigest"
					>{{
						digestCardId
							? $t('meetings.recorder.insights.digestSent')
							: $t('meetings.recorder.insights.digestToDecisions')
					}}</Button
				>
				<Button
					size="sm"
					variant="outline"
					data-testid="insights-chat-toggle"
					:disabled="sendingChat"
					@click="toggleChatPicker"
					>{{ $t('meetings.recorder.insights.discussWithAgent') }}</Button
				>
				<Button size="sm" variant="outline" @click="copy">{{
					copied
						? $t('meetings.recorder.copied')
						: $t('meetings.recorder.insights.copy')
				}}</Button>
				<Button
					v-if="insights.actionItems.length"
					size="sm"
					variant="outline"
					@click="sendActions"
					>{{ $t('meetings.recorder.insights.sendActions') }}</Button
				>
			</div>
		</div>

		<div
			v-if="insights && pagePickerOpen"
			data-testid="insights-page-picker"
			class="flex flex-col gap-2 rounded-md border border-line bg-surface-sunken p-2.5 text-sm text-ink"
		>
			<div class="flex flex-wrap items-end gap-2">
				<label class="flex flex-col gap-1 text-xs text-ink-subtle">
					<span>{{ $t('meetings.recorder.insights.pageWorkspace') }}</span>
					<select
						v-model.number="selectedWorkspaceId"
						data-testid="insights-page-workspace"
						:disabled="savingPage || loadingPageTargets"
						class="rounded-md border border-line bg-surface-base px-2 py-1 text-xs text-ink focus:ring-1 focus:ring-primary focus:outline-none disabled:opacity-50"
					>
						<option v-for="ws in workspaces" :key="ws.id" :value="ws.id">
							{{ ws.name }}
						</option>
					</select>
				</label>
				<label class="flex flex-col gap-1 text-xs text-ink-subtle">
					<span>{{ $t('meetings.recorder.insights.pageParent') }}</span>
					<select
						v-model="selectedParentId"
						data-testid="insights-page-parent"
						:disabled="savingPage || loadingPageTargets"
						class="rounded-md border border-line bg-surface-base px-2 py-1 text-xs text-ink focus:ring-1 focus:ring-primary focus:outline-none disabled:opacity-50"
					>
						<option :value="null">
							{{ $t('meetings.recorder.insights.pageRoot') }}
						</option>
						<option
							v-for="opt in parentPageOptions"
							:key="opt.id"
							:value="opt.id"
						>
							{{ `${'— '.repeat(opt.depth)}${opt.title}` }}
						</option>
					</select>
				</label>
				<div class="flex items-center gap-1.5">
					<Button
						size="sm"
						data-testid="insights-page-confirm"
						:disabled="savingPage || !selectedWorkspaceId"
						@click="confirmSavePage"
						>{{
							savingPage
								? $t('meetings.recorder.insights.savingPage')
								: isUpdatingSameWorkspace
									? $t('meetings.recorder.insights.pageConfirmUpdate')
									: $t('meetings.recorder.insights.pageConfirmSave')
						}}</Button
					>
					<Button
						size="sm"
						variant="ghost"
						:disabled="savingPage"
						@click="pagePickerOpen = false"
						>{{ $t('meetings.recorder.cancel') }}</Button
					>
				</div>
			</div>
			<p v-if="loadingPageTargets" class="text-xs text-ink-subtle">
				{{ $t('meetings.recorder.insights.pageLoading') }}
			</p>
		</div>

		<div
			v-if="insights && chatPickerOpen"
			data-testid="insights-chat-picker"
			class="flex flex-col gap-2 rounded-md border border-line bg-surface-sunken p-2.5 text-sm text-ink"
		>
			<p v-if="loadingChatRooms" class="text-xs text-ink-subtle">
				{{ $t('meetings.recorder.insights.chatLoading') }}
			</p>
			<p v-else-if="!chatRooms.length" class="text-xs text-ink-subtle">
				{{ $t('meetings.recorder.insights.chatEmpty') }}
			</p>
			<div v-else class="flex flex-wrap items-end gap-2">
				<label class="flex flex-col gap-1 text-xs text-ink-subtle">
					<span>{{ $t('meetings.recorder.insights.chatSession') }}</span>
					<select
						v-model="selectedRoomKey"
						data-testid="insights-chat-session"
						:disabled="sendingChat"
						class="max-w-xs rounded-md border border-line bg-surface-base px-2 py-1 text-xs text-ink focus:ring-1 focus:ring-primary focus:outline-none disabled:opacity-50"
					>
						<option
							v-for="room in chatRooms"
							:key="keyOfRoom(room)"
							:value="keyOfRoom(room)"
						>
							{{ roomLabel(room) }}
						</option>
					</select>
				</label>
				<div class="flex items-center gap-1.5">
					<Button
						size="sm"
						data-testid="insights-chat-send"
						:disabled="sendingChat || !pickedChatRoom"
						@click="confirmSendChat"
						>{{
							sendingChat
								? $t('meetings.recorder.insights.chatSending')
								: $t('meetings.recorder.insights.chatSend')
						}}</Button
					>
					<Button
						size="sm"
						variant="ghost"
						:disabled="sendingChat"
						@click="chatPickerOpen = false"
						>{{ $t('meetings.recorder.cancel') }}</Button
					>
				</div>
			</div>
		</div>

		<p
			v-if="bridgeNotice"
			role="status"
			data-testid="insights-bridge-notice"
			class="rounded-md border border-emerald-300 bg-emerald-50 px-2.5 py-1.5 text-xs text-emerald-800 dark:border-emerald-700 dark:bg-emerald-950/40 dark:text-emerald-200"
		>
			{{ bridgeNotice }}
		</p>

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

		<div v-if="!processing" class="flex flex-wrap items-center gap-3">
			<Button size="sm" :disabled="!canProcess" @click="start">{{
				insights
					? $t('meetings.recorder.insights.reprocess')
					: $t('meetings.recorder.insights.process')
			}}</Button>
			<label class="flex items-center gap-1.5 text-xs text-ink-subtle">
				<input
					v-model="autoDigest"
					type="checkbox"
					data-testid="insights-auto-digest"
				/>
				<span>{{ $t('meetings.recorder.insights.autoDigest') }}</span>
			</label>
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
				<ul class="flex list-disc flex-col gap-1.5 pl-5">
					<li
						v-for="(item, index) in insights.actionItems"
						:key="index"
						class="flex flex-wrap items-center justify-between gap-2"
					>
						<span>
							<span v-if="item.startMs !== null" class="font-mono text-xs"
								>[{{ formatDuration(item.startMs) }}]</span
							>
							<span v-if="item.owner" class="font-medium">
								{{ item.owner }}:</span
							>
							{{ item.text }}
						</span>
						<span class="inline-flex flex-wrap items-center gap-1.5">
							<span
								v-if="taskRefFor(item)"
								data-testid="action-item-task-badge"
								class="rounded-full bg-emerald-100 px-2 py-0.5 text-xs font-medium text-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-200"
								>{{
									$t('meetings.recorder.insights.taskCreated', {
										id: taskRefFor(item)?.taskId,
									})
								}}</span
							>
							<Button
								v-else
								size="sm"
								variant="outline"
								data-testid="action-item-add-task"
								:disabled="creatingTaskKeys.has(keyOfActionItem(item))"
								@click="addTaskForItem(item)"
								>{{ $t('meetings.recorder.insights.addTask') }}</Button
							>
							<span
								v-if="promiseRefFor(item)"
								data-testid="action-item-promise-badge"
								class="rounded-full bg-sky-100 px-2 py-0.5 text-xs font-medium text-sky-800 dark:bg-sky-950/60 dark:text-sky-200"
								>{{
									promiseRefFor(item)?.dueAtIso
										? $t('meetings.recorder.insights.promiseScheduled', {
												time: promiseRefFor(item)?.dueAtIso?.slice(0, 16),
											})
										: $t('meetings.recorder.insights.promiseCreated')
								}}</span
							>
							<Button
								v-else
								size="sm"
								variant="outline"
								data-testid="action-item-add-promise"
								:disabled="creatingPromiseKeys.has(keyOfActionItem(item))"
								@click="addPromiseForItem(item)"
								>{{ $t('meetings.recorder.insights.addPromise') }}</Button
							>
						</span>
					</li>
				</ul>
			</section>
			<section v-if="promises.length" class="flex flex-col gap-2">
				<h4 class="font-medium">
					{{ $t('meetings.recorder.insights.promises') }}
				</h4>
				<div v-if="madePromises.length" class="flex flex-col gap-1">
					<p class="text-xs font-medium text-ink-subtle">
						{{ $t('meetings.recorder.insights.promisesMade') }}
					</p>
					<ul class="flex flex-col gap-1.5">
						<li
							v-for="entry in madePromises"
							:key="entry.key"
							class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-surface-base px-2.5 py-1.5"
						>
							<div class="flex flex-wrap items-baseline gap-1.5">
								<span
									v-if="entry.item.startMs !== null"
									class="font-mono text-xs text-ink-subtle"
									>[{{ formatDuration(entry.item.startMs) }}]</span
								>
								<span v-if="entry.item.counterparty" class="font-medium">
									{{ entry.item.counterparty }}:</span
								>
								<span>{{ entry.item.text }}</span>
								<span
									v-if="entry.item.dueHint"
									class="rounded-full bg-surface-hover px-1.5 py-0.5 text-xs text-ink-subtle"
									>{{
										$t('meetings.recorder.insights.promiseDue', {
											due: entry.item.dueHint,
										})
									}}</span
								>
							</div>
							<Button
								size="sm"
								variant="outline"
								:disabled="
									addedPromises.has(entry.key) || creatingPromise === entry.key
								"
								@click="createPromiseTask(entry.item, entry.key)"
								>{{
									addedPromises.has(entry.key)
										? $t('meetings.recorder.insights.promiseAdded')
										: $t('meetings.recorder.insights.addPromise')
								}}</Button
							>
						</li>
					</ul>
				</div>
				<div v-if="receivedPromises.length" class="flex flex-col gap-1">
					<p class="text-xs font-medium text-ink-subtle">
						{{ $t('meetings.recorder.insights.promisesReceived') }}
					</p>
					<ul class="flex flex-col gap-1.5">
						<li
							v-for="entry in receivedPromises"
							:key="entry.key"
							class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line bg-surface-base px-2.5 py-1.5"
						>
							<div class="flex flex-wrap items-baseline gap-1.5">
								<span
									v-if="entry.item.startMs !== null"
									class="font-mono text-xs text-ink-subtle"
									>[{{ formatDuration(entry.item.startMs) }}]</span
								>
								<span v-if="entry.item.counterparty" class="font-medium">
									{{ entry.item.counterparty }}:</span
								>
								<span>{{ entry.item.text }}</span>
								<span
									v-if="entry.item.dueHint"
									class="rounded-full bg-surface-hover px-1.5 py-0.5 text-xs text-ink-subtle"
									>{{
										$t('meetings.recorder.insights.promiseDue', {
											due: entry.item.dueHint,
										})
									}}</span
								>
							</div>
							<Button
								size="sm"
								variant="outline"
								:disabled="
									addedPromises.has(entry.key) || creatingPromise === entry.key
								"
								@click="createPromiseTask(entry.item, entry.key)"
								>{{
									addedPromises.has(entry.key)
										? $t('meetings.recorder.insights.promiseAdded')
										: $t('meetings.recorder.insights.addWaiting')
								}}</Button
							>
						</li>
					</ul>
				</div>
			</section>
			<section v-if="insights.openQuestions.length">
				<div class="mb-1 flex flex-wrap items-center justify-between gap-2">
					<h4 class="font-medium">
						{{ $t('meetings.recorder.insights.openQuestions') }}
					</h4>
					<Button
						size="sm"
						variant="outline"
						data-testid="insights-send-questions"
						:disabled="sendingQuestions"
						@click="sendQuestions"
						>{{
							questionsCardId
								? $t('meetings.recorder.insights.questionsSent')
								: $t('meetings.recorder.insights.questionsToDecisions')
						}}</Button
					>
				</div>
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
	import type { Workspace } from '@/actions/tmgr/workspaces';
	import { getWorkspaces } from '@/actions/tmgr/workspaces';
	import { Button } from '@/components/ui/button';
	import { t } from '@/i18n';
	import { roomKey, type RoomInfo } from '@/manager/types';
	import {
		actionItemKey,
		createPromiseFromActionItem,
		createTaskFromActionItem,
		listManagerChatRooms,
		loadPagesForWorkspace,
		readAutoDigestEnabled,
		readBridgeState,
		readLastPageTarget,
		saveOrUpdateMeetingPage,
		sendMeetingDigestToDecisions,
		sendMeetingToManagerChat,
		sendOpenQuestionsToDecisions,
		writeAutoDigestEnabled,
		type RecordingBridgeState,
	} from '@/utils/meetings/postMeetingBridge';
	import {
		listenProcess,
		recorderLlmStatus,
		recorderProcess,
		recorderProcessCancel,
		type InsightsActionItem,
		type InsightsPromise,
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
		promiseDraft,
		promiseTaskDescription,
		promiseTaskTitle,
		type ImportDraft,
	} from '@/utils/meetings/recorderFormat';
	import type { PageOption } from '@/utils/quickAddPage';
	import {
		computed,
		defineComponent,
		getCurrentInstance,
		onMounted,
		onUnmounted,
		ref,
		watch,
		type PropType,
	} from 'vue';
	import { useStore } from 'vuex';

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
			let store: ReturnType<typeof useStore> | null = null;
			if (getCurrentInstance()) {
				try {
					store = useStore();
				} catch {
					store = null;
				}
			}
			const llm = ref<LlmStatus | null>(null);
			const confirmed = ref(false);
			const processing = ref(false);
			const progress = ref<ProcessProgress | null>(null);
			const error = ref<string | null>(null);
			const copied = ref(false);
			const bridgeNotice = ref<string | null>(null);
			const bridgeState = ref<RecordingBridgeState>(
				readBridgeState(props.detail.meta.id),
			);
			const autoDigest = ref(readAutoDigestEnabled());
			const pendingAutoDigest = ref(false);
			let autoDigestBaselineGen = 0;
			let pageLoadSeq = 0;

			const pagePickerOpen = ref(false);
			const loadingPageTargets = ref(false);
			const savingPage = ref(false);
			const workspaces = ref<Workspace[]>([]);
			const selectedWorkspaceId = ref<number>(0);
			const selectedParentId = ref<number | null>(null);
			const parentPageOptions = ref<PageOption[]>([]);

			const chatPickerOpen = ref(false);
			const loadingChatRooms = ref(false);
			const sendingChat = ref(false);
			const chatRooms = ref<RoomInfo[]>([]);
			const selectedRoomKey = ref<string>('');

			const sendingDigest = ref(false);
			const sendingQuestions = ref(false);
			const creatingTaskKeys = ref<Set<string>>(new Set());
			const creatingPromiseKeys = ref<Set<string>>(new Set());
			const creatingPromise = ref<string | null>(null);
			const addedPromises = ref<Set<string>>(new Set());
			let unlisten: Promise<(() => void) | null> = Promise.resolve(null);

			const insights = computed<RecorderInsights | null>(
				() => props.detail.insights,
			);
			const promises = computed<InsightsPromise[]>(
				() => insights.value?.promises ?? [],
			);
			const keyedPromises = computed(() =>
				promises.value.map((item, index) => ({
					key: `${item.direction}:${index}:${item.text}`,
					item,
				})),
			);
			const madePromises = computed(() =>
				keyedPromises.value.filter((entry) => entry.item.direction === 'made'),
			);
			const receivedPromises = computed(() =>
				keyedPromises.value.filter(
					(entry) => entry.item.direction === 'received',
				),
			);
			const stale = computed(() => props.detail.insightsStale);
			const savedPage = computed(() => bridgeState.value.page ?? null);
			const digestCardId = computed(
				() => bridgeState.value.digestCardId ?? null,
			);
			const questionsCardId = computed(
				() => bridgeState.value.questionsCardId ?? null,
			);
			const isUpdatingSameWorkspace = computed(
				() => !!bridgeState.value.pagesByWorkspace[selectedWorkspaceId.value],
			);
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
			const pickedChatRoom = computed(
				() =>
					chatRooms.value.find(
						(room) => roomKey(room.room) === selectedRoomKey.value,
					) ?? null,
			);

			const refreshBridgeState = () => {
				bridgeState.value = readBridgeState(props.detail.meta.id);
			};

			watch(autoDigest, (value) => {
				writeAutoDigestEnabled(value);
			});

			watch(
				() => props.detail.meta.id,
				() => {
					refreshBridgeState();
					bridgeNotice.value = null;
					error.value = null;
					pagePickerOpen.value = false;
					chatPickerOpen.value = false;
					pendingAutoDigest.value = false;
				},
			);

			const loadParentPages = async (
				workspaceId: number,
				preferredParent: number | null,
			) => {
				const seq = ++pageLoadSeq;
				if (!workspaceId) {
					parentPageOptions.value = [];
					selectedParentId.value = null;
					return;
				}
				loadingPageTargets.value = true;
				try {
					const options = await loadPagesForWorkspace(workspaceId);
					if (seq !== pageLoadSeq || workspaceId !== selectedWorkspaceId.value)
						return;
					parentPageOptions.value = options;
					selectedParentId.value =
						preferredParent !== null &&
						options.some((opt) => opt.id === preferredParent)
							? preferredParent
							: null;
				} catch (caught) {
					if (seq !== pageLoadSeq || workspaceId !== selectedWorkspaceId.value)
						return;
					parentPageOptions.value = [];
					selectedParentId.value = null;
					error.value = errorMessage(caught);
				} finally {
					if (seq === pageLoadSeq) {
						loadingPageTargets.value = false;
					}
				}
			};

			watch(selectedWorkspaceId, (nextWs, prevWs) => {
				if (!pagePickerOpen.value || !nextWs || nextWs === prevWs) return;
				const remembered = readLastPageTarget();
				const savedInWs = bridgeState.value.pagesByWorkspace[nextWs];
				const preferredParent = savedInWs
					? savedInWs.parentId
					: remembered?.workspaceId === nextWs
						? remembered.parentId
						: null;
				void loadParentPages(nextWs, preferredParent);
			});

			const togglePagePicker = async () => {
				if (pagePickerOpen.value) {
					pagePickerOpen.value = false;
					return;
				}
				error.value = null;
				bridgeNotice.value = null;
				chatPickerOpen.value = false;
				loadingPageTargets.value = true;
				try {
					const list = await getWorkspaces();
					workspaces.value = list;
					const remembered = readLastPageTarget();
					const preferredWs =
						savedPage.value?.workspaceId ??
						remembered?.workspaceId ??
						(list.find((ws) => ws.is_default) ?? list[0])?.id ??
						0;
					const resolvedWs = list.some((ws) => ws.id === preferredWs)
						? preferredWs
						: (list[0]?.id ?? 0);
					selectedWorkspaceId.value = resolvedWs;
					pagePickerOpen.value = true;
					const savedInWs = bridgeState.value.pagesByWorkspace[resolvedWs];
					const preferredParent = savedInWs
						? savedInWs.parentId
						: remembered?.workspaceId === resolvedWs
							? remembered.parentId
							: null;
					await loadParentPages(resolvedWs, preferredParent);
				} catch (caught) {
					pagePickerOpen.value = true;
					error.value = errorMessage(caught);
					loadingPageTargets.value = false;
				}
			};

			const confirmSavePage = async () => {
				if (!insights.value || !selectedWorkspaceId.value || savingPage.value)
					return;
				error.value = null;
				bridgeNotice.value = null;
				savingPage.value = true;
				try {
					const result = await saveOrUpdateMeetingPage(props.detail, {
						workspaceId: selectedWorkspaceId.value,
						parentId: selectedParentId.value,
					});
					refreshBridgeState();
					pagePickerOpen.value = false;
					bridgeNotice.value = result.updated
						? t('meetings.recorder.insights.pageUpdated', {
								id: result.page.id,
							})
						: t('meetings.recorder.insights.pageSaved', {
								id: result.page.id,
							});
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					savingPage.value = false;
				}
			};

			const keyOfActionItem = (item: InsightsActionItem) => actionItemKey(item);

			const taskRefFor = (item: InsightsActionItem) =>
				bridgeState.value.tasks[actionItemKey(item)] ?? null;

			const promiseRefFor = (item: InsightsActionItem) =>
				bridgeState.value.promises[actionItemKey(item)] ?? null;

			const addTaskForItem = async (item: InsightsActionItem) => {
				const key = actionItemKey(item);
				if (creatingTaskKeys.value.has(key) || taskRefFor(item)) return;
				error.value = null;
				bridgeNotice.value = null;
				creatingTaskKeys.value = new Set(creatingTaskKeys.value).add(key);
				try {
					const result = await createTaskFromActionItem(props.detail, item);
					refreshBridgeState();
					bridgeNotice.value = t('meetings.recorder.insights.taskCreated', {
						id: result.taskId,
					});
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					const next = new Set(creatingTaskKeys.value);
					next.delete(key);
					creatingTaskKeys.value = next;
				}
			};

			const addPromiseForItem = async (item: InsightsActionItem) => {
				const key = actionItemKey(item);
				if (creatingPromiseKeys.value.has(key) || promiseRefFor(item)) return;
				error.value = null;
				bridgeNotice.value = null;
				creatingPromiseKeys.value = new Set(creatingPromiseKeys.value).add(key);
				try {
					const result = await createPromiseFromActionItem(props.detail, item);
					refreshBridgeState();
					bridgeNotice.value = result.dueAtIso
						? t('meetings.recorder.insights.promiseScheduled', {
								time: result.dueAtIso.slice(0, 16),
							})
						: t('meetings.recorder.insights.promiseCreated');
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					const next = new Set(creatingPromiseKeys.value);
					next.delete(key);
					creatingPromiseKeys.value = next;
				}
			};

			const sendDigest = async () => {
				if (!insights.value || sendingDigest.value) return;
				error.value = null;
				bridgeNotice.value = null;
				sendingDigest.value = true;
				try {
					await sendMeetingDigestToDecisions(props.detail, {
						titlePrefix: t('meetings.recorder.insights.digestTitlePrefix'),
						question: t('meetings.recorder.insights.digestQuestion'),
						optionApplyAll: t(
							'meetings.recorder.insights.digestOptionApplyAll',
						),
						optionSavePage: t(
							'meetings.recorder.insights.digestOptionSavePage',
						),
						optionIgnore: t('meetings.recorder.insights.digestOptionIgnore'),
					});
					refreshBridgeState();
					bridgeNotice.value = t('meetings.recorder.insights.digestSent');
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					sendingDigest.value = false;
				}
			};

			const sendQuestions = async () => {
				if (!insights.value?.openQuestions.length || sendingQuestions.value)
					return;
				error.value = null;
				bridgeNotice.value = null;
				sendingQuestions.value = true;
				try {
					await sendOpenQuestionsToDecisions(props.detail, {
						titlePrefix: t('meetings.recorder.insights.questionsTitlePrefix'),
						optionDiscuss: t(
							'meetings.recorder.insights.questionsOptionDiscuss',
						),
						optionDefer: t('meetings.recorder.insights.questionsOptionDefer'),
						optionDismiss: t(
							'meetings.recorder.insights.questionsOptionDismiss',
						),
					});
					refreshBridgeState();
					bridgeNotice.value = t('meetings.recorder.insights.questionsSent');
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					sendingQuestions.value = false;
				}
			};

			const keyOfRoom = (room: RoomInfo) => roomKey(room.room);

			const roomLabel = (room: RoomInfo) => {
				const parts = [room.title || room.room.machine];
				if (room.agent) parts.push(`[${room.agent}]`);
				if (room.project) parts.push(`· ${room.project}`);
				return parts.join(' ');
			};

			const toggleChatPicker = async () => {
				if (chatPickerOpen.value) {
					chatPickerOpen.value = false;
					return;
				}
				error.value = null;
				bridgeNotice.value = null;
				chatPickerOpen.value = true;
				pagePickerOpen.value = false;
				loadingChatRooms.value = true;
				try {
					const rooms = await listManagerChatRooms();
					chatRooms.value = rooms;
					selectedRoomKey.value = rooms.length ? roomKey(rooms[0].room) : '';
				} catch (caught) {
					chatRooms.value = [];
					selectedRoomKey.value = '';
					error.value = errorMessage(caught);
				} finally {
					loadingChatRooms.value = false;
				}
			};

			const confirmSendChat = async () => {
				const target = pickedChatRoom.value;
				if (!insights.value || !target || sendingChat.value) return;
				error.value = null;
				bridgeNotice.value = null;
				sendingChat.value = true;
				try {
					await sendMeetingToManagerChat(target.room, props.detail);
					chatPickerOpen.value = false;
					bridgeNotice.value = t('meetings.recorder.insights.chatSent', {
						session: target.title || target.room.machine,
					});
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					sendingChat.value = false;
				}
			};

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
					if (autoDigest.value) {
						const currentGen = props.detail.insights?.generatedAt ?? 0;
						if (currentGen > autoDigestBaselineGen && insights.value) {
							pendingAutoDigest.value = false;
							void sendDigest();
						} else {
							pendingAutoDigest.value = true;
						}
					}
					emit('processed');
					return;
				}
				if (payload.phase === 'cancelled') {
					processing.value = false;
					progress.value = null;
					pendingAutoDigest.value = false;
					return;
				}
				if (payload.phase === 'failed') {
					processing.value = false;
					progress.value = null;
					pendingAutoDigest.value = false;
					error.value = payload.error ?? t('meetings.recorder.insights.failed');
					return;
				}
				progress.value = payload;
			};

			watch(
				() => props.detail.insights?.generatedAt,
				(generatedAt) => {
					if (
						!pendingAutoDigest.value ||
						!generatedAt ||
						generatedAt <= autoDigestBaselineGen ||
						!insights.value
					)
						return;
					pendingAutoDigest.value = false;
					if (autoDigest.value) {
						void sendDigest();
					}
				},
			);

			const start = async () => {
				error.value = null;
				processing.value = true;
				progress.value = null;
				pendingAutoDigest.value = false;
				autoDigestBaselineGen = props.detail.insights?.generatedAt ?? 0;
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

			const createPromiseTask = async (item: InsightsPromise, key: string) => {
				if (addedPromises.value.has(key) || creatingPromise.value === key) {
					return;
				}
				error.value = null;
				const workspace = store?.getters?.currentWorkspace;
				if (!workspace?.id) {
					emit('import', promiseDraft(props.detail.meta, item));
					return;
				}
				creatingPromise.value = key;
				try {
					const [
						{ createTask },
						{ getStatusesOfWorkspace },
						{ pickDefaultStatusId },
					] = await Promise.all([
						import('@/actions/tmgr/tasks'),
						import('@/actions/tmgr/statuses'),
						import('@/utils/defaultStatus'),
					]);
					const statuses = await getStatusesOfWorkspace(workspace.id);
					const statusId = pickDefaultStatusId(statuses);
					if (statusId === undefined) {
						error.value = t('meetings.recorder.insights.promiseNoWorkspace');
						return;
					}
					await createTask({
						title: promiseTaskTitle(item),
						description: promiseTaskDescription(item, props.detail.meta.title),
						workspace_id: workspace.id,
						status_id: statusId,
						status: 'created',
						is_daily_routine: false,
					} as never);
					const next = new Set(addedPromises.value);
					next.add(key);
					addedPromises.value = next;
				} catch (caught) {
					error.value = errorMessage(caught);
				} finally {
					creatingPromise.value = null;
				}
			};

			onMounted(() => {
				unlisten = listenProcess(onProgress).catch(() => null);
				void refreshLlm();
			});

			onUnmounted(() => {
				void unlisten.then((stop) => stop?.());
			});

			return {
				addPromiseForItem,
				addTaskForItem,
				addedPromises,
				autoDigest,
				bridgeNotice,
				canProcess,
				cancelProcess,
				chatPickerOpen,
				chatRooms,
				confirmSavePage,
				confirmSendChat,
				confirmed,
				copied,
				copy,
				createPromiseTask,
				creatingPromise,
				creatingPromiseKeys,
				creatingTaskKeys,
				digestCardId,
				error,
				formatDuration,
				insights,
				isUpdatingSameWorkspace,
				keyOfActionItem,
				keyOfRoom,
				llmMessage,
				loadingChatRooms,
				loadingPageTargets,
				madePromises,
				needsConfirm,
				pagePickerOpen,
				parentPageOptions,
				percent,
				pickedChatRoom,
				processing,
				progressLabel,
				promiseRefFor,
				promises,
				questionsCardId,
				receivedPromises,
				remoteHost,
				roomLabel,
				savedPage,
				savingPage,
				selectedParentId,
				selectedRoomKey,
				selectedWorkspaceId,
				sendActions,
				sendDigest,
				sendQuestions,
				sendingChat,
				sendingDigest,
				sendingQuestions,
				stale,
				start,
				taskRefFor,
				toggleChatPicker,
				togglePagePicker,
				workspaces,
			};
		},
	});
</script>
