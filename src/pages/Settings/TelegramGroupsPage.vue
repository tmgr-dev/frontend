<template>
	<PageContainer width="narrow">
		<PageHeader :title="$t('settings.telegramGroups.title')">
			<template #subtitle>{{
				$t('settings.telegramGroups.subtitle')
			}}</template>
		</PageHeader>

		<p
			v-if="error"
			class="mb-4 text-sm text-destructive"
			role="alert"
			data-testid="telegram-groups-error"
		>
			{{ error }}
		</p>

		<p v-if="loading" class="text-sm text-ink-subtle">
			{{ $t('settings.telegramGroups.loading') }}
		</p>

		<p v-else-if="!canManage" class="text-sm text-ink-subtle">
			{{ $t('settings.telegramGroups.askAdmin') }}
		</p>

		<div v-else class="flex flex-col gap-6">
			<SettingsSection
				:title="$t('settings.telegramGroups.link.title')"
				:description="$t('settings.telegramGroups.link.description')"
				data-testid="telegram-link-group"
			>
				<Button v-if="!code" :disabled="busy" @click="createCode">
					{{ $t('settings.telegramGroups.link.create') }}
				</Button>
				<div v-else class="flex flex-col gap-3 text-sm text-ink">
					<ol class="flex list-decimal flex-col gap-2 pl-5">
						<li v-if="code.link">
							{{ $t('settings.telegramGroups.link.stepOpen') }}
							<a
								:href="code.link"
								target="_blank"
								rel="noopener noreferrer"
								class="font-medium text-brand underline"
								data-testid="telegram-startgroup-link"
								>{{ $t('settings.telegramGroups.link.openTelegram') }}</a
							>
						</li>
						<li>
							{{ $t('settings.telegramGroups.link.stepCommand') }}
							<span class="mt-1 flex items-center gap-2">
								<code
									class="rounded bg-surface-sunken px-2 py-1 font-mono text-xs break-all"
									data-testid="telegram-link-command"
									>{{ code.command }}</code
								>
								<Button variant="outline" size="sm" @click="copyCommand">
									{{
										copied
											? $t('settings.telegramGroups.link.copied')
											: $t('settings.telegramGroups.link.copy')
									}}
								</Button>
							</span>
						</li>
					</ol>
					<p class="text-ink-subtle">
						{{
							$t('settings.telegramGroups.link.expires', {
								time: expiresAt,
							})
						}}
						{{ $t('settings.telegramGroups.link.adminOnly') }}
					</p>
					<div>
						<Button
							variant="outline"
							size="sm"
							:disabled="busy"
							@click="reload"
						>
							{{ $t('settings.telegramGroups.link.done') }}
						</Button>
					</div>
				</div>
			</SettingsSection>

			<SettingsSection
				:title="$t('settings.telegramGroups.chats.title')"
				data-testid="telegram-linked-groups"
			>
				<p v-if="!chats.length" class="text-sm text-ink-subtle">
					{{ $t('settings.telegramGroups.chats.empty') }}
				</p>
				<ul v-else class="flex flex-col gap-3">
					<li
						v-for="chat in chats"
						:key="chat.id"
						class="rounded-md border border-border p-3"
						data-testid="telegram-linked-group"
					>
						<div
							class="flex items-center justify-between gap-3 text-sm text-ink"
						>
							<span class="min-w-0 truncate">
								{{ chat.title || $t('settings.telegramGroups.chats.untitled') }}
								<span
									class="ml-1 rounded px-1.5 py-0.5 text-xs"
									:class="
										chat.active
											? 'bg-status-done text-status-done-fg'
											: 'bg-muted text-muted-foreground'
									"
								>
									{{
										chat.active
											? $t('settings.telegramGroups.chats.active')
											: $t('settings.telegramGroups.chats.inactive')
									}}
								</span>
							</span>
							<AlertDialog>
								<AlertDialogTrigger as-child>
									<Button
										variant="outline"
										size="sm"
										class="text-destructive hover:text-destructive"
									>
										{{ $t('settings.telegramGroups.chats.unlink') }}
									</Button>
								</AlertDialogTrigger>
								<AlertDialogContent>
									<AlertDialogHeader>
										<AlertDialogTitle>{{
											$t('settings.telegramGroups.chats.unlinkTitle')
										}}</AlertDialogTitle>
										<AlertDialogDescription>
											{{ $t('settings.telegramGroups.chats.unlinkBody') }}
										</AlertDialogDescription>
									</AlertDialogHeader>
									<AlertDialogFooter>
										<AlertDialogCancel>{{
											$t('common.actions.cancel')
										}}</AlertDialogCancel>
										<AlertDialogAction
											class="bg-destructive text-destructive-foreground shadow-xs hover:bg-destructive/90"
											@click="unlinkChat(chat)"
										>
											{{ $t('settings.telegramGroups.chats.unlink') }}
										</AlertDialogAction>
									</AlertDialogFooter>
								</AlertDialogContent>
							</AlertDialog>
						</div>
						<p v-if="!chat.active" class="mt-2 text-xs text-ink-subtle">
							{{ $t('settings.telegramGroups.chats.inactiveHint') }}
						</p>
						<p v-if="chat.topics.length" class="mt-2 text-xs text-ink-subtle">
							{{ $t('settings.telegramGroups.chats.topics') }}
							{{ chat.topics.map((topic) => topic.name).join(', ') }}
						</p>
						<p v-else-if="chat.is_forum" class="mt-2 text-xs text-ink-subtle">
							{{ $t('settings.telegramGroups.chats.topicHint') }}
						</p>
					</li>
				</ul>
			</SettingsSection>
		</div>
	</PageContainer>
</template>

<script lang="ts">
	import { getWorkspaceModules } from '@/actions/tmgr/modules';
	import {
		createTelegramChatLinkCode,
		getTelegramChats,
		unlinkTelegramChat,
		type TelegramChat,
		type TelegramChatLinkCode,
	} from '@/actions/tmgr/telegram';
	import PageContainer from '@/components/layouts/PageContainer.vue';
	import PageHeader from '@/components/layouts/PageHeader.vue';
	import SettingsSection from '@/components/layouts/SettingsSection.vue';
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
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { currentLocale, t } from '@/i18n';
	import { computed, defineComponent, onMounted, ref } from 'vue';
	import { useStore } from 'vuex';

	/** TM-1133: link Telegram groups to the current workspace; /task in a linked group creates tasks here. */
	export default defineComponent({
		name: 'TelegramGroupsPage',
		components: {
			PageContainer,
			PageHeader,
			SettingsSection,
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
		setup() {
			setDocumentTitle(t('settings.telegramGroups.title'));
			const store = useStore();
			const workspaceId = computed(() =>
				Number(
					store.state.user?.settings?.find(
						(s: any) => s.key === 'current_workspace',
					)?.value,
				),
			);
			const loading = ref(true);
			const busy = ref(false);
			const canManage = ref(false);
			const chats = ref<TelegramChat[]>([]);
			const code = ref<TelegramChatLinkCode | null>(null);
			const copied = ref(false);
			const error = ref('');

			const expiresAt = computed(() =>
				code.value
					? new Intl.DateTimeFormat(currentLocale(), {
							hour: '2-digit',
							minute: '2-digit',
						}).format(new Date(code.value.expires_at))
					: '',
			);

			const loadChats = async () => {
				chats.value = await getTelegramChats(workspaceId.value);
			};

			const reload = async () => {
				busy.value = true;
				error.value = '';
				try {
					await loadChats();
					code.value = null;
					copied.value = false;
				} catch {
					error.value = t('settings.telegramGroups.loadFailed');
				} finally {
					busy.value = false;
				}
			};

			const createCode = async () => {
				busy.value = true;
				error.value = '';
				try {
					code.value = await createTelegramChatLinkCode(workspaceId.value);
				} catch {
					error.value = t('settings.telegramGroups.link.failed');
				} finally {
					busy.value = false;
				}
			};

			const copyCommand = async () => {
				if (!code.value) return;
				try {
					await navigator.clipboard.writeText(code.value.command);
					copied.value = true;
				} catch {
					copied.value = false;
				}
			};

			const unlinkChat = async (chat: TelegramChat) => {
				error.value = '';
				try {
					await unlinkTelegramChat(workspaceId.value, chat.id);
					chats.value = chats.value.filter((item) => item.id !== chat.id);
				} catch {
					error.value = t('settings.telegramGroups.chats.unlinkFailed');
				}
			};

			onMounted(async () => {
				try {
					const modules = await getWorkspaceModules(workspaceId.value).catch(
						() => null,
					);
					canManage.value = !!modules?.canManage;
					if (canManage.value) await loadChats();
				} catch {
					error.value = t('settings.telegramGroups.loadFailed');
				} finally {
					loading.value = false;
				}
			});

			return {
				loading,
				busy,
				canManage,
				chats,
				code,
				copied,
				error,
				expiresAt,
				createCode,
				copyCommand,
				reload,
				unlinkChat,
			};
		},
	});
</script>
