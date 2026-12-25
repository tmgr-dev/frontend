<template>
	<section
		class="flex flex-col gap-3 rounded-card border border-line bg-surface-sunken p-3"
		aria-labelledby="pre-meeting-brief-title"
	>
		<div class="flex flex-wrap items-center justify-between gap-2">
			<div class="flex items-center gap-2">
				<h3 id="pre-meeting-brief-title" class="text-sm font-semibold text-ink">
					{{ $t('meetings.recorder.brief.title') }}
				</h3>
				<span
					v-if="brief"
					class="rounded-full bg-surface px-2 py-0.5 text-xs font-medium text-ink-subtle"
				>
					{{
						$t('meetings.recorder.brief.totalCount', { count: totalMatches })
					}}
				</span>
			</div>
			<button
				v-if="brief"
				type="button"
				class="text-xs font-medium text-ink-subtle hover:text-ink"
				:aria-expanded="!collapsed"
				@click="collapsed = !collapsed"
			>
				{{
					collapsed
						? $t('meetings.recorder.brief.expand')
						: $t('meetings.recorder.brief.collapse')
				}}
			</button>
		</div>

		<form
			class="flex flex-wrap items-center gap-2"
			@submit.prevent="prepareBrief"
		>
			<Input
				v-model="topicDraft"
				class="min-w-[12rem] flex-1 sm:max-w-xs"
				:placeholder="$t('meetings.recorder.brief.topicPlaceholder')"
				:disabled="loading"
				:aria-label="$t('meetings.recorder.brief.topicLabel')"
			/>
			<Button
				size="sm"
				variant="outline"
				type="submit"
				:disabled="loading || !topicDraft.trim()"
			>
				{{
					loading
						? $t('meetings.recorder.brief.preparing')
						: brief
							? $t('meetings.recorder.brief.refresh')
							: $t('meetings.recorder.brief.prepare')
				}}
			</Button>
		</form>

		<p v-if="error" role="alert" class="text-xs text-destructive">
			{{ error }}
		</p>

		<template v-if="brief && !collapsed">
			<p
				v-if="brief.warnings.length"
				role="status"
				class="rounded-md border border-amber-300 bg-amber-50 px-2.5 py-1.5 text-xs text-amber-800 dark:border-amber-700 dark:bg-amber-950/40 dark:text-amber-200"
			>
				{{
					$t('meetings.recorder.brief.partialWarning', {
						sources: warningLabels,
					})
				}}
			</p>

			<p v-if="totalMatches === 0" class="text-xs text-ink-subtle">
				{{ $t('meetings.recorder.brief.empty') }}
			</p>

			<div v-else class="flex flex-col gap-3 text-sm text-ink">
				<div v-if="brief.tasks.length" class="flex flex-col gap-1.5">
					<h4
						class="text-xs font-semibold tracking-wide text-ink-subtle uppercase"
					>
						{{ $t('meetings.recorder.brief.groups.tasks') }}
						({{ brief.tasks.length }})
					</h4>
					<ul class="flex flex-col gap-1">
						<li
							v-for="task in brief.tasks"
							:key="task.id"
							class="flex flex-col rounded-md border border-line bg-surface px-2.5 py-1.5"
						>
							<div class="flex flex-wrap items-center justify-between gap-1.5">
								<a
									v-if="task.route"
									:href="task.route"
									class="font-medium text-ink hover:underline"
									@click.prevent="navigate(task.route)"
								>
									{{ task.title }}
								</a>
								<span v-else class="font-medium text-ink">
									{{ task.title }}
								</span>
								<div class="flex items-center gap-1.5 text-xs text-ink-subtle">
									<span v-if="task.category">{{ task.category }}</span>
									<span
										v-if="task.status"
										class="rounded bg-surface-sunken px-1.5 py-0.5"
									>
										{{ task.status }}
									</span>
								</div>
							</div>
							<p
								v-if="task.snippet"
								class="line-clamp-1 text-xs text-ink-subtle"
							>
								{{ task.snippet }}
							</p>
						</li>
					</ul>
				</div>

				<div v-if="brief.pages.length" class="flex flex-col gap-1.5">
					<h4
						class="text-xs font-semibold tracking-wide text-ink-subtle uppercase"
					>
						{{ $t('meetings.recorder.brief.groups.pages') }}
						({{ brief.pages.length }})
					</h4>
					<ul class="flex flex-col gap-1">
						<li
							v-for="page in brief.pages"
							:key="page.id"
							class="flex flex-col rounded-md border border-line bg-surface px-2.5 py-1.5"
						>
							<div class="flex flex-wrap items-center justify-between gap-1.5">
								<a
									v-if="page.route"
									:href="page.route"
									class="font-medium text-ink hover:underline"
									@click.prevent="navigate(page.route)"
								>
									{{ page.title }}
								</a>
								<span v-else class="font-medium text-ink">
									{{ page.title }}
								</span>
								<span
									class="rounded bg-surface-sunken px-1.5 py-0.5 text-xs text-ink-subtle"
								>
									{{ page.type }}
								</span>
							</div>
							<p
								v-if="page.snippet"
								class="line-clamp-1 text-xs text-ink-subtle"
							>
								{{ page.snippet }}
							</p>
						</li>
					</ul>
				</div>

				<div v-if="brief.promises.length" class="flex flex-col gap-1.5">
					<h4
						class="text-xs font-semibold tracking-wide text-ink-subtle uppercase"
					>
						{{ $t('meetings.recorder.brief.groups.promises') }}
						({{ brief.promises.length }})
					</h4>
					<ul class="flex flex-col gap-1">
						<li
							v-for="item in brief.promises"
							:key="item.id"
							class="flex flex-col rounded-md border border-line bg-surface px-2.5 py-1.5"
						>
							<div class="flex flex-wrap items-center justify-between gap-1.5">
								<a
									v-if="item.route"
									:href="item.route"
									class="font-medium text-ink hover:underline"
									@click.prevent="navigate(item.route)"
								>
									{{ item.title }}
								</a>
								<span v-else class="font-medium text-ink">
									{{ item.title }}
								</span>
								<span
									class="rounded bg-amber-100 px-1.5 py-0.5 text-xs text-amber-900 dark:bg-amber-950/60 dark:text-amber-200"
								>
									{{ promiseKindLabel(item.kind) }}
								</span>
							</div>
							<p
								v-if="item.detail"
								class="line-clamp-1 text-xs text-ink-subtle"
							>
								{{ item.detail }}
							</p>
						</li>
					</ul>
				</div>
			</div>

			<div
				class="flex flex-wrap items-center gap-2 border-t border-line pt-2.5"
			>
				<Button size="sm" variant="outline" @click="copyBrief">
					{{
						copied
							? $t('meetings.recorder.copied')
							: $t('meetings.recorder.brief.copy')
					}}
				</Button>
				<Button
					size="sm"
					variant="outline"
					:disabled="sendingChat"
					@click="sendToManagerChat"
				>
					{{
						sendingChat
							? $t('meetings.recorder.brief.sendingChat')
							: $t('meetings.recorder.brief.sendToChat')
					}}
				</Button>
				<Button
					v-if="!recording"
					size="sm"
					:disabled="!canRecord"
					:title="
						canRecord
							? undefined
							: $t('meetings.recorder.brief.recordDisabledHint')
					"
					@click="emitStartRecording"
				>
					{{ $t('meetings.recorder.brief.startRecording') }}
				</Button>
			</div>

			<p
				v-if="chatStatus"
				role="status"
				class="text-xs"
				:class="chatStatusError ? 'text-destructive' : 'text-ink-subtle'"
			>
				{{ chatStatus }}
			</p>
		</template>
	</section>
</template>

<script lang="ts">
	import { Button } from '@/components/ui/button';
	import { Input } from '@/components/ui/input';
	import { t } from '@/i18n';
	import store from '@/store';
	import {
		fetchPreMeetingBrief,
		formatPreMeetingBriefMarkdown,
		listManagerChatSessions,
		selectManagerChatSession,
		sendBriefToManagerChat,
		type BriefMarkdownLabels,
		type BriefPromiseKind,
		type BriefSourceKey,
		type PreMeetingBrief,
	} from '@/utils/meetings/preMeetingBrief';
	import { errorMessage } from '@/utils/meetings/recorderFormat';
	import {
		computed,
		defineComponent,
		getCurrentInstance,
		onUnmounted,
		ref,
		watch,
	} from 'vue';

	export default defineComponent({
		name: 'PreMeetingBrief',
		components: {
			Button,
			Input,
		},
		props: {
			meetingTitle: {
				type: String,
				default: '',
			},
			canRecord: {
				type: Boolean,
				default: false,
			},
			recording: {
				type: Boolean,
				default: false,
			},
		},
		emits: ['update:meetingTitle', 'start-recording'],
		setup(props, { emit }) {
			const instance = getCurrentInstance();
			const topicDraft = ref(props.meetingTitle);
			const loading = ref(false);
			const brief = ref<PreMeetingBrief | null>(null);
			const collapsed = ref(false);
			const error = ref<string | null>(null);
			const copied = ref(false);
			const sendingChat = ref(false);
			const chatStatus = ref<string | null>(null);
			const chatStatusError = ref(false);

			let requestSeq = 0;
			let activeController: AbortController | null = null;
			let activeTopic: string | null = null;
			let copyTimer: ReturnType<typeof setTimeout> | null = null;
			let disposed = false;

			const invalidateForTopicChange = (nextTopic: string) => {
				const normalized = nextTopic.trim();
				if (loading.value && activeTopic !== normalized) {
					activeController?.abort();
					activeController = null;
					requestSeq += 1;
					loading.value = false;
					activeTopic = null;
				}
				if (brief.value && brief.value.topic !== normalized) {
					brief.value = null;
					chatStatus.value = null;
					chatStatusError.value = false;
					error.value = null;
				}
			};

			watch(
				() => props.meetingTitle,
				(value) => {
					if (value !== topicDraft.value) {
						topicDraft.value = value;
					}
				},
			);

			watch(topicDraft, (value) => {
				invalidateForTopicChange(value);
				if (value !== props.meetingTitle) {
					emit('update:meetingTitle', value);
				}
			});

			const workspaceCode = computed<string | null>(() => {
				const code = store?.getters?.currentWorkspace?.code;
				return typeof code === 'string' && code.trim() ? code.trim() : null;
			});

			const totalMatches = computed(() => {
				if (!brief.value) return 0;
				return (
					brief.value.tasks.length +
					brief.value.pages.length +
					brief.value.promises.length
				);
			});

			const sourceLabel = (source: BriefSourceKey): string => {
				if (source === 'tasks')
					return t('meetings.recorder.brief.groups.tasks');
				if (source === 'pages')
					return t('meetings.recorder.brief.groups.pages');
				return t('meetings.recorder.brief.groups.promises');
			};

			const warningLabels = computed(() =>
				(brief.value?.warnings ?? []).map(sourceLabel).join(', '),
			);

			const promiseKindLabel = (kind: BriefPromiseKind): string => {
				if (kind === 'decision')
					return t('meetings.recorder.brief.kinds.decision');
				if (kind === 'promise')
					return t('meetings.recorder.brief.kinds.promise');
				return t('meetings.recorder.brief.kinds.waiting');
			};

			const markdownLabels = (): BriefMarkdownLabels => ({
				heading: t('meetings.recorder.brief.title'),
				tasks: t('meetings.recorder.brief.groups.tasks'),
				pages: t('meetings.recorder.brief.groups.pages'),
				promises: t('meetings.recorder.brief.groups.promises'),
				empty: t('meetings.recorder.brief.empty'),
				kindDecision: t('meetings.recorder.brief.kinds.decision'),
				kindPromise: t('meetings.recorder.brief.kinds.promise'),
				kindWaiting: t('meetings.recorder.brief.kinds.waiting'),
			});

			const prepareBrief = async () => {
				const topic = topicDraft.value.trim();
				if (!topic) return;

				activeController?.abort();
				const controller = new AbortController();
				activeController = controller;
				activeTopic = topic;
				const seq = ++requestSeq;

				loading.value = true;
				error.value = null;
				chatStatus.value = null;
				chatStatusError.value = false;

				try {
					const result = await fetchPreMeetingBrief(topic, {
						workspaceCode: workspaceCode.value,
						signal: controller.signal,
					});
					if (disposed || seq !== requestSeq) return;
					brief.value = result;
					collapsed.value = false;
				} catch (caught) {
					if (disposed || seq !== requestSeq) return;
					if (caught instanceof Error && caught.name === 'AbortError') return;
					error.value = errorMessage(caught);
				} finally {
					if (!disposed && seq === requestSeq) {
						loading.value = false;
						activeTopic = null;
					}
				}
			};

			const copyBrief = async () => {
				if (!brief.value) return;
				error.value = null;
				const markdown = formatPreMeetingBriefMarkdown(
					brief.value,
					markdownLabels(),
				);
				try {
					if (!navigator.clipboard?.writeText) {
						throw new Error('Clipboard unavailable');
					}
					await navigator.clipboard.writeText(markdown);
					copied.value = true;
					if (copyTimer) clearTimeout(copyTimer);
					copyTimer = setTimeout(() => {
						copied.value = false;
					}, 1500);
				} catch {
					error.value = t('meetings.recorder.copyFailed');
				}
			};

			const sendToManagerChat = async () => {
				if (!brief.value || sendingChat.value) return;
				sendingChat.value = true;
				chatStatus.value = null;
				chatStatusError.value = false;
				const markdown = formatPreMeetingBriefMarkdown(
					brief.value,
					markdownLabels(),
				);
				try {
					const sessions = await listManagerChatSessions();
					if (disposed) return;
					const target = selectManagerChatSession(sessions);
					if (!target) {
						chatStatus.value = t('meetings.recorder.brief.noChatSessions');
						chatStatusError.value = true;
						return;
					}
					await sendBriefToManagerChat(target.room, markdown);
					if (disposed) return;
					chatStatus.value = t('meetings.recorder.brief.sentToChat', {
						title: target.title,
					});
				} catch {
					if (disposed) return;
					chatStatus.value = t('meetings.recorder.brief.sendChatFailed');
					chatStatusError.value = true;
				} finally {
					if (!disposed) {
						sendingChat.value = false;
					}
				}
			};

			const navigate = (route: string) => {
				const router = instance?.appContext?.config?.globalProperties?.$router;
				if (router && typeof router.push === 'function') {
					void router.push(route);
				}
			};

			const emitStartRecording = () => {
				emit('start-recording');
			};

			onUnmounted(() => {
				disposed = true;
				activeController?.abort();
				if (copyTimer) {
					clearTimeout(copyTimer);
					copyTimer = null;
				}
			});

			return {
				brief,
				chatStatus,
				chatStatusError,
				collapsed,
				copied,
				copyBrief,
				emitStartRecording,
				error,
				loading,
				navigate,
				prepareBrief,
				promiseKindLabel,
				sendToManagerChat,
				sendingChat,
				topicDraft,
				totalMatches,
				warningLabels,
			};
		},
	});
</script>
