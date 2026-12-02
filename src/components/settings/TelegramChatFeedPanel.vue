<template>
	<div class="mt-3 flex flex-col gap-4" data-testid="telegram-feed-panel">
		<p
			v-if="error"
			class="text-sm text-destructive"
			role="alert"
			data-testid="telegram-feed-error"
		>
			{{ error }}
		</p>

		<div class="flex flex-wrap items-center justify-between gap-3">
			<p class="text-sm text-ink" data-testid="telegram-feed-state">
				{{
					chat.feed_enabled
						? $t('settings.telegramGroups.feed.on')
						: $t('settings.telegramGroups.feed.off')
				}}
			</p>
			<Button
				v-if="chat.feed_enabled"
				variant="outline"
				size="sm"
				:disabled="busy"
				@click="setFeed(false)"
			>
				{{ $t('settings.telegramGroups.feed.turnOff') }}
			</Button>
			<AlertDialog v-else>
				<AlertDialogTrigger as-child>
					<Button size="sm" :disabled="busy">
						{{ $t('settings.telegramGroups.feed.turnOn') }}
					</Button>
				</AlertDialogTrigger>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>{{
							$t('settings.telegramGroups.feed.consentTitle')
						}}</AlertDialogTitle>
						<AlertDialogDescription>
							{{ $t('settings.telegramGroups.feed.consentBody') }}
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>{{
							$t('common.actions.cancel')
						}}</AlertDialogCancel>
						<AlertDialogAction @click="setFeed(true)">
							{{ $t('settings.telegramGroups.feed.consentConfirm') }}
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>
		</div>

		<label class="flex flex-wrap items-center gap-2 text-sm text-ink">
			{{ $t('settings.telegramGroups.feed.language') }}
			<select
				:value="chat.language"
				:class="SELECT"
				:disabled="busy"
				data-testid="telegram-feed-language"
				@change="
					setLanguage(
						($event.target as HTMLSelectElement).value as TelegramFeedLanguage,
					)
				"
			>
				<option v-for="language in LANGUAGES" :key="language" :value="language">
					{{ $t(`settings.telegramGroups.feed.languages.${language}`) }}
				</option>
			</select>
		</label>

		<div class="flex flex-col gap-3">
			<p class="text-sm font-medium text-ink">
				{{ $t('settings.telegramGroups.feed.rules') }}
			</p>
			<p
				v-if="loading"
				class="text-sm text-ink-subtle"
				data-testid="telegram-feed-loading"
			>
				{{ $t('settings.telegramGroups.loading') }}
			</p>
			<template v-else>
				<p v-if="!rules.length" class="text-sm text-ink-subtle">
					{{ $t('settings.telegramGroups.feed.noRules') }}
				</p>
				<ul
					v-else
					class="divide-y divide-border flex flex-col rounded-md border border-border"
				>
					<li
						v-for="rule in rules"
						:key="rule.id"
						class="flex items-center justify-between gap-3 px-3 py-2 text-sm text-ink"
						data-testid="telegram-feed-rule"
					>
						<span class="min-w-0">{{ describe(rule) }}</span>
						<Button variant="outline" size="sm" @click="removeRule(rule.id)">
							{{ $t('settings.telegramGroups.feed.delete') }}
						</Button>
					</li>
				</ul>

				<form class="flex flex-col gap-3" @submit.prevent="addRule">
					<div class="flex flex-wrap gap-2">
						<select
							v-model="draft.message_thread_id"
							:class="SELECT"
							data-testid="telegram-feed-topic"
						>
							<option :value="null">
								{{ $t('settings.telegramGroups.feed.group') }}
							</option>
							<option
								v-for="topic in chat.topics"
								:key="topic.message_thread_id"
								:value="topic.message_thread_id"
							>
								{{ topicName(topic.message_thread_id) }}
							</option>
						</select>
						<select v-model="draft.project_category_id" :class="SELECT">
							<option :value="null">
								{{ $t('settings.telegramGroups.feed.allProjects') }}
							</option>
							<option
								v-for="category in categories"
								:key="category.id"
								:value="category.id"
							>
								{{ category.title }}
							</option>
						</select>
						<select v-model="draft.min_priority" :class="SELECT">
							<option :value="null">
								{{ $t('settings.telegramGroups.feed.anyPriority') }}
							</option>
							<option v-for="p in PRIORITIES" :key="p" :value="p">
								{{ priorityLabel(p) }}
							</option>
						</select>
					</div>
					<div class="flex flex-wrap gap-x-4 gap-y-1">
						<label
							v-for="event in EVENTS"
							:key="event"
							class="flex items-center gap-2 text-sm text-ink"
						>
							<input
								v-model="draft.events"
								type="checkbox"
								:value="event"
								class="h-4 w-4 rounded border-border accent-primary"
							/>
							{{ $t(`settings.telegramGroups.feed.events.${event}`) }}
						</label>
					</div>
					<div
						v-if="
							draft.events.includes('task_status_changed') && statuses.length
						"
						class="flex flex-col gap-1"
					>
						<p class="text-sm text-ink">
							{{ $t('settings.telegramGroups.feed.statuses') }}
						</p>
						<div class="flex flex-wrap gap-x-4 gap-y-1">
							<label
								v-for="status in statuses"
								:key="status.id"
								class="flex items-center gap-2 text-sm text-ink"
							>
								<input
									v-model="draft.status_ids"
									type="checkbox"
									:value="status.id"
									class="h-4 w-4 rounded border-border accent-primary"
								/>
								{{ status.name }}
							</label>
						</div>
						<p class="text-xs text-ink-subtle">
							{{ $t('settings.telegramGroups.feed.statusesHint') }}
						</p>
					</div>
					<div>
						<Button
							type="submit"
							size="sm"
							:disabled="!draft.events.length || busy"
						>
							{{ $t('settings.telegramGroups.feed.add') }}
						</Button>
					</div>
				</form>
			</template>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		getCategoriesOfWorkspace,
		type Category,
	} from '@/actions/tmgr/categories';
	import { getStatusesOfWorkspace, type Status } from '@/actions/tmgr/statuses';
	import {
		createTelegramChatSubscription,
		deleteTelegramChatSubscription,
		getTelegramChatSubscriptions,
		updateTelegramChat,
		type TelegramChat,
		type TelegramChatSubscription,
		type TelegramChatSubscriptionInput,
		type TelegramFeedEvent,
		type TelegramFeedLanguage,
	} from '@/actions/tmgr/telegram';
	import {
		AlertDialog,
		AlertDialogAction,
		AlertDialogCancel,
		AlertDialogContent,
		AlertDialogDescription,
		AlertDialogFooter,
		AlertDialogHeader,
		AlertDialogTitle,
		AlertDialogTrigger,
	} from '@/components/ui/alert-dialog';
	import { Button } from '@/components/ui/button';
	import { t } from '@/i18n';
	import {
		defineComponent,
		onBeforeUnmount,
		reactive,
		ref,
		watch,
		type PropType,
	} from 'vue';

	const SELECT =
		'h-9 rounded-md border border-border bg-background px-2 text-sm text-ink';
	const EVENTS: TelegramFeedEvent[] = [
		'task_created',
		'task_status_changed',
		'task_assigned',
		'comment_created',
	];
	const PRIORITIES = ['low', 'medium', 'high', 'urgent'] as const;
	const LANGUAGES: TelegramFeedLanguage[] = ['en', 'ru'];

	const emptyDraft = (): TelegramChatSubscriptionInput => ({
		message_thread_id: null,
		project_category_id: null,
		events: [],
		min_priority: null,
		status_ids: [],
	});

	/** The backend's reason, e.g. 422 {message: "telegram_module_off"}. */
	const reasonOf = (error: unknown): string | undefined =>
		(error as { response?: { data?: { message?: string } } })?.response?.data
			?.message;

	/**
	 * TM-1133: a linked group's task feed. Turning it on is a separate consent (everyone in the group sees what it
	 * posts); rules pick the events, project, minimum priority, target statuses and forum topic.
	 */
	export default defineComponent({
		name: 'TelegramChatFeedPanel',
		components: {
			AlertDialog,
			AlertDialogAction,
			AlertDialogCancel,
			AlertDialogContent,
			AlertDialogDescription,
			AlertDialogFooter,
			AlertDialogHeader,
			AlertDialogTitle,
			AlertDialogTrigger,
			Button,
		},
		props: {
			workspaceId: { type: Number, required: true },
			chat: { type: Object as PropType<TelegramChat>, required: true },
		},
		emits: ['updated'],
		setup(props, { emit }) {
			const loading = ref(true);
			const busy = ref(false);
			const error = ref('');
			const rules = ref<TelegramChatSubscription[]>([]);
			const categories = ref<Category[]>([]);
			const statuses = ref<Status[]>([]);
			const draft = reactive<TelegramChatSubscriptionInput>(emptyDraft());
			let loadGeneration = 0;
			let rulesMutationEpoch = 0;

			const priorityLabel = (priority: string) =>
				t('settings.telegramGroups.feed.minPriority', {
					priority: t(`settings.telegramGroups.feed.priorities.${priority}`),
				});

			const topicName = (thread: number | null) => {
				if (thread === null) return t('settings.telegramGroups.feed.group');
				const name =
					props.chat.topics.find((topic) => topic.message_thread_id === thread)
						?.name ?? `#${thread}`;
				return t('settings.telegramGroups.feed.topic', { name });
			};

			const describe = (rule: TelegramChatSubscription) => {
				const project =
					rule.project_category_id === null
						? t('settings.telegramGroups.feed.allProjects')
						: (categories.value.find((c) => c.id === rule.project_category_id)
								?.title ?? `#${rule.project_category_id}`);
				const events = rule.events
					.map((event) => t(`settings.telegramGroups.feed.events.${event}`))
					.join(', ');
				const parts = [
					`${topicName(rule.message_thread_id)} · ${project}: ${events}`,
					rule.min_priority
						? priorityLabel(rule.min_priority)
						: t('settings.telegramGroups.feed.anyPriority'),
				];
				if (rule.status_ids.length) {
					const names = rule.status_ids
						.map(
							(id) =>
								statuses.value.find((status) => status.id === id)?.name ??
								`#${id}`,
						)
						.join(', ');
					parts.push(
						t('settings.telegramGroups.feed.onlyInto', { statuses: names }),
					);
				}
				return parts.join(' · ');
			};

			const update = async (patch: {
				feed_enabled?: boolean;
				language?: TelegramFeedLanguage;
			}) => {
				const generation = loadGeneration;
				const wsId = props.workspaceId;
				const chatId = props.chat.id;
				busy.value = true;
				error.value = '';
				try {
					const updated = await updateTelegramChat(wsId, chatId, patch);
					if (generation !== loadGeneration) return;
					emit('updated', updated);
				} catch (failure) {
					if (generation !== loadGeneration) return;
					error.value =
						reasonOf(failure) === 'telegram_module_off'
							? t('settings.telegramGroups.feed.moduleOff')
							: t('settings.telegramGroups.feed.updateFailed');
				} finally {
					if (generation === loadGeneration) busy.value = false;
				}
			};

			const setFeed = (enabled: boolean) => update({ feed_enabled: enabled });
			const setLanguage = (language: TelegramFeedLanguage) =>
				update({ language });

			const addRule = async () => {
				const generation = loadGeneration;
				const wsId = props.workspaceId;
				const chatId = props.chat.id;
				rulesMutationEpoch += 1;
				busy.value = true;
				error.value = '';
				try {
					const input: TelegramChatSubscriptionInput = {
						...draft,
						events: [...draft.events],
						status_ids: draft.events.includes('task_status_changed')
							? [...draft.status_ids]
							: [],
					};
					const created = await createTelegramChatSubscription(
						wsId,
						chatId,
						input,
					);
					if (generation !== loadGeneration) return;
					rules.value = [
						...rules.value.filter((rule) => rule.id !== created.id),
						created,
					];
					Object.assign(draft, emptyDraft());
				} catch {
					if (generation !== loadGeneration) return;
					error.value = t('settings.telegramGroups.feed.addFailed');
				} finally {
					if (generation === loadGeneration) busy.value = false;
				}
			};

			const removeRule = async (id: number) => {
				const generation = loadGeneration;
				const wsId = props.workspaceId;
				const chatId = props.chat.id;
				rulesMutationEpoch += 1;
				error.value = '';
				try {
					await deleteTelegramChatSubscription(wsId, chatId, id);
					if (generation !== loadGeneration) return;
					rules.value = rules.value.filter((rule) => rule.id !== id);
				} catch {
					if (generation !== loadGeneration) return;
					error.value = t('settings.telegramGroups.feed.deleteFailed');
				}
			};

			watch(
				() => [props.workspaceId, props.chat.id] as const,
				async ([wsId, chatId]) => {
					const generation = ++loadGeneration;
					const mutationEpoch = rulesMutationEpoch;
					loading.value = true;
					busy.value = false;
					error.value = '';
					rules.value = [];
					categories.value = [];
					statuses.value = [];
					Object.assign(draft, emptyDraft());

					const [loaded, categoryList, statusList] = await Promise.allSettled([
						getTelegramChatSubscriptions(wsId, chatId),
						getCategoriesOfWorkspace(wsId),
						getStatusesOfWorkspace(wsId),
					]);
					if (generation !== loadGeneration) return;

					categories.value =
						categoryList.status === 'fulfilled' ? categoryList.value : [];
					statuses.value =
						statusList.status === 'fulfilled' ? statusList.value : [];
					if (mutationEpoch === rulesMutationEpoch) {
						if (loaded.status === 'fulfilled') rules.value = loaded.value;
						else error.value = t('settings.telegramGroups.feed.loadFailed');
					}
					loading.value = false;
				},
				{ immediate: true },
			);

			onBeforeUnmount(() => {
				loadGeneration += 1;
			});

			return {
				SELECT,
				EVENTS,
				PRIORITIES,
				LANGUAGES,
				loading,
				busy,
				error,
				rules,
				categories,
				statuses,
				draft,
				priorityLabel,
				topicName,
				describe,
				setFeed,
				setLanguage,
				addRule,
				removeRule,
			};
		},
	});
</script>
