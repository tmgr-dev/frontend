<script setup lang="ts">
	import AsyncContent from '@/components/async/AsyncContent.vue';

	import WindowControls from '@/components/desktop/WindowControls.vue';
	import { hasNativeTitleBar, isDesktopApp } from '@/utils/desktop';

	import SidebarCategoriesSection from '@/components/categories/SidebarCategoriesSection.vue';
	import ActiveCursorAgents from '@/components/cursor/ActiveCursorAgents.vue';
	import DesktopAppBar from '@/components/desktop/DesktopAppBar.vue';
	import LocalMoveBanner from '@/components/desktop/LocalMoveBanner.vue';
	import LocalOnlyBanner from '@/components/desktop/LocalOnlyBanner.vue';
	import LocalUpgradeHost from '@/components/desktop/LocalUpgradeHost.vue';
	import DesktopWorkspacePill from '@/components/desktop/DesktopWorkspacePill.vue';
	import MoveToCloudHost from '@/components/desktop/MoveToCloudHost.vue';
	import Confirm from '@/components/general/Confirm.vue';
	import EmailVerifyBanner from '@/components/general/EmailVerifyBanner.vue';
	import GlobalSearch from '@/components/general/GlobalSearch.vue';
	import ModulesPicker from '@/components/general/ModulesPicker.vue';
	import NotificationBell from '@/components/notifications/NotificationBell.vue';
	import SidebarPagesSection from '@/components/pagesNav/SidebarPagesSection.vue';
	import {
		Breadcrumb,
		BreadcrumbItem,
		BreadcrumbLink,
		BreadcrumbList,
		BreadcrumbSeparator,
	} from '@/components/ui/breadcrumb';
	import { Button } from '@/components/ui/button';
	import {
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
	} from '@/components/ui/dialog';
	import { Separator } from '@/components/ui/separator';
	import {
		Sidebar,
		SidebarContent,
		SidebarFooter,
		SidebarGroup,
		SidebarGroupLabel,
		SidebarHeader,
		SidebarInset,
		SidebarMenu,
		SidebarMenuButton,
		SidebarMenuItem,
		SidebarProvider,
		SidebarRail,
		SidebarTrigger,
	} from '@/components/ui/sidebar';
	import AddTaskModalTrigger from '@/components/ui/sidebar/AddTaskModalTrigger.vue';
	import SidebarMobileCloser from '@/components/ui/sidebar/SidebarMobileCloser.vue';
	import { useWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { usePusher } from '@/composable/usePusher';
	import { listChats } from '@/actions/tmgr/chats';
	import { useNavHistory } from '@/composable/useNavHistory';
	import { isLocalWorkspaceId } from '@/local/classify';
	import { t } from '@/i18n';
	import store from '@/store';
	import HelpMenu from '@/tours/ui/HelpMenu.vue';
	import { pagesAvailable } from '@/utils/pagesTree';
	import { useDebounceFn, useEventListener, useMediaQuery } from '@vueuse/core';
	import {
		ArchiveIcon,
		ArrowLeft,
		ArrowRight,
		ClipboardListIcon,
		Inbox,
		LayoutDashboard,
		Sparkles,
		SquareKanban,
	} from 'lucide-vue-next';
	import {
		computed,
		defineAsyncComponent,
		onBeforeUnmount,
		ref,
		watch,
	} from 'vue';
	import { useRoute } from 'vue-router';
	import RailBottom from '@/components/desktop/rail/RailBottom.vue';
	import { railBottomEl } from '@/components/desktop/rail/railHost';
	import ToolsNavList from './nav/ToolsNavList.vue';
	import UserMenu from './nav/UserMenu.vue';
	import WorkspaceMenu from './nav/WorkspaceMenu.vue';
	import { NAV_ACTIVE } from './nav/navClasses';

	const AiAssistantPanel = defineAsyncComponent(
		() => import('@/components/agent/AiAssistantPanel.vue'),
	);

	const LocalAgentPanel = defineAsyncComponent(
		() => import('@/components/agent/LocalAgentPanel.vue'),
	);

	const route = useRoute();
	const { isFeatureEnabled, showSurface } = useFeatureToggles();

	const isDesktop = isDesktopApp();
	const navHistory = useNavHistory();
	const { canBack, canForward } = navHistory;
	const isLocalOnly = computed(() => store.getters.isLocalOnly === true);
	const isMobile = useMediaQuery('(max-width: 768px)');
	const isLocalWorkspace = computed(() =>
		isLocalWorkspaceId(store.getters.currentWorkspaceId),
	);
	const showAskAi = computed(
		() => !isDesktop && !isLocalOnly.value && isFeatureEnabled('ai.assistant'),
	);
	const showChats = computed(
		() =>
			!isLocalOnly.value && !isLocalWorkspace.value && showSurface('chats.nav'),
	);
	const showWindowControls = isDesktop && !hasNativeTitleBar();
	const pagesEnabled = computed(() =>
		pagesAvailable(activeWorkspace.value, isFeatureEnabled('pages')),
	);
	const metaTitle = computed(() => {
		return store.state.metaTitle || '';
	});

	watch(
		() => {
			try {
				return route?.meta?.title;
			} catch {
				return null;
			}
		},
		(newTitle) => {
			if (newTitle && !store.state.metaTitle) {
				store.commit('setMetaTitle', t(newTitle as string));
				setDocumentTitle(t(newTitle as string));
			}
		},
		{ immediate: true },
	);
	const {
		activeWorkspace,
		sidebarPending,
		sidebarError,
		loadSidebar,
		showExitConfirm,
		workspaceToExit,
		confirmExitWorkspace,
		cancelExitWorkspace,
		showLocalDialog,
		localName,
		localError,
		creatingLocal,
		createLocalWorkspaceFromDialog,
	} = useWorkspaceSwitcher();
	const chatsUnread = ref(0);
	async function refreshChatsUnread() {
		const workspaceId = activeWorkspace.value?.id;
		if (!showChats.value || !workspaceId) {
			chatsUnread.value = 0;
			return;
		}
		try {
			const chats = await listChats(Number(workspaceId));
			if (Number(activeWorkspace.value?.id) !== Number(workspaceId)) return;
			chatsUnread.value = chats.reduce((sum, c) => sum + (c.unread ?? 0), 0);
		} catch {
			chatsUnread.value = 0;
		}
	}
	const refreshChatsUnreadDebounced = useDebounceFn(refreshChatsUnread, 500);
	useEventListener(window, 'focus', refreshChatsUnreadDebounced);
	watch(
		() => [showChats.value, activeWorkspace.value?.id],
		refreshChatsUnread,
		{ immediate: true },
	);
	let chatsChannel: string | null = null;
	let chatsSubscription: string | null = null;
	watch(
		() => [showChats.value, store.state.user?.id],
		([enabled, userId]) => {
			if (chatsChannel && chatsSubscription) {
				usePusher().unsubscribeHandler(chatsChannel, chatsSubscription);
				chatsChannel = chatsSubscription = null;
			}
			if (!enabled || !userId) return;
			chatsChannel = `App.User.${userId}`;
			chatsSubscription = usePusher().subscribeToUser(Number(userId), {
				onChatEvent: () => {
					refreshChatsUnreadDebounced();
				},
			});
		},
		{ immediate: true },
	);
	onBeforeUnmount(() => {
		if (chatsChannel && chatsSubscription) {
			usePusher().unsubscribeHandler(chatsChannel, chatsSubscription);
		}
	});
</script>

<template>
	<SidebarProvider>
		<SidebarMobileCloser>
			<Sidebar
				collapsible="icon"
				v-if="store.getters.canUseApp"
				data-tour="nav.sidebar"
			>
				<SidebarHeader>
					<AsyncContent
						:pending="sidebarPending"
						:loaded="true"
						:error="sidebarError"
						:retry="loadSidebar"
					/>
					<SidebarMenu>
						<WorkspaceMenu />
					</SidebarMenu>
					<SidebarMenu v-if="!isMobile" data-testid="sidebar-quick-actions">
						<SidebarMenuItem>
							<GlobalSearch variant="sidebar" />
						</SidebarMenuItem>
					</SidebarMenu>
				</SidebarHeader>

				<SidebarContent>
					<SidebarGroup>
						<SidebarGroupLabel>{{ $t('nav.sidebar.main') }}</SidebarGroupLabel>

						<SidebarMenu>
							<SidebarMenuItem v-if="isFeatureEnabled('dashboard')">
								<SidebarMenuButton as-child>
									<router-link
										:class="NAV_ACTIVE"
										:to="
											activeWorkspace?.code
												? `/${activeWorkspace.code}/dashboard`
												: '/app'
										"
									>
										<LayoutDashboard />
										<span>{{ $t('nav.sidebar.dashboard') }}</span>
									</router-link>
								</SidebarMenuButton>
							</SidebarMenuItem>

							<SidebarMenuItem>
								<SidebarMenuButton as-child>
									<router-link
										:class="NAV_ACTIVE"
										:to="
											activeWorkspace?.code
												? `/${activeWorkspace.code}/list`
												: '/list'
										"
									>
										<ClipboardListIcon />
										<span>{{ $t('nav.sidebar.list') }}</span>
									</router-link>
								</SidebarMenuButton>
							</SidebarMenuItem>

							<SidebarMenuItem v-if="showSurface('board.nav')">
								<SidebarMenuButton as-child>
									<router-link
										:class="NAV_ACTIVE"
										:to="
											activeWorkspace?.code
												? `/${activeWorkspace.code}/board`
												: '/board'
										"
									>
										<SquareKanban />
										<span>{{ $t('nav.sidebar.board') }}</span>
									</router-link>
								</SidebarMenuButton>
							</SidebarMenuItem>

							<SidebarMenuItem v-if="isFeatureEnabled('daily_routines')">
								<SidebarMenuButton
									as-child
									:tooltip="
										activeWorkspace?.is_local
											? $t('nav.sidebar.localRoutinesTooltip')
											: undefined
									"
								>
									<router-link
										to="/routines"
										:class="NAV_ACTIVE"
										:title="
											activeWorkspace?.is_local
												? $t('nav.sidebar.localRoutinesTooltip')
												: undefined
										"
									>
										<Inbox />
										<span class="flex min-w-0 items-center gap-1.5">
											<span class="truncate">{{
												activeWorkspace?.is_local
													? $t('nav.sidebar.localRoutines')
													: $t('nav.sidebar.dailyRoutines')
											}}</span>
											<span
												v-if="activeWorkspace?.is_local"
												class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-2xs font-semibold text-amber-600 uppercase dark:text-amber-400"
												data-testid="local-routines-menu-badge"
												>{{ $t('nav.sidebar.local') }}</span
											>
										</span>
									</router-link>
								</SidebarMenuButton>
							</SidebarMenuItem>

							<SidebarMenuItem>
								<SidebarMenuButton as-child>
									<router-link
										data-tour="nav.archive"
										:class="NAV_ACTIVE"
										:to="
											activeWorkspace?.code
												? `/${activeWorkspace.code}/archive`
												: '/archive'
										"
									>
										<ArchiveIcon />
										<span>{{ $t('nav.sidebar.archive') }}</span>
									</router-link>
								</SidebarMenuButton>
							</SidebarMenuItem>
						</SidebarMenu>
					</SidebarGroup>

					<SidebarCategoriesSection
						v-if="isFeatureEnabled('categories') && activeWorkspace?.code"
						:workspace-code="activeWorkspace.code"
					/>

					<SidebarPagesSection
						v-if="pagesEnabled && activeWorkspace?.code"
						:workspace-id="Number(activeWorkspace.id)"
						:workspace-code="activeWorkspace.code"
					/>

					<ToolsNavList :show-chats="showChats" :chats-unread="chatsUnread" />
				</SidebarContent>

				<SidebarFooter>
					<SidebarMenu>
						<SidebarMenuItem
							v-if="isLocalOnly"
							class="group-data-[collapsible=icon]:hidden"
						>
							<Button
								class="w-full"
								size="sm"
								data-testid="sidebar-create-account"
								data-tour="nav.create-account"
								@click="$router.push({ name: 'Register' })"
							>
								{{ $t('nav.sidebar.createAccount') }}
							</Button>
						</SidebarMenuItem>
						<UserMenu />
					</SidebarMenu>
				</SidebarFooter>
				<SidebarRail />
			</Sidebar>

			<SidebarInset
				class="app-canvas pt-[var(--titlebar-h,0px)] pb-[var(--statusbar-h,0px)]"
			>
				<DesktopAppBar />
				<EmailVerifyBanner />
				<LocalOnlyBanner v-if="isDesktop" />
				<LocalMoveBanner v-if="isDesktop && !isLocalOnly" />
				<header
					v-if="store.getters.canUseApp"
					data-tauri-drag-region
					:class="
						isDesktop
							? 'fixed inset-x-0 top-0 z-30 flex h-[var(--titlebar-h)] items-center gap-2 bg-sidebar'
							: 'flex h-16 shrink-0 items-center gap-2 transition-[width,height] ease-linear group-has-[[data-collapsible=icon]]/sidebar-wrapper:h-12'
					"
				>
					<div
						data-tauri-drag-region
						class="flex flex-1 items-center gap-2 px-4"
						:class="{ 'md:px-6': !isDesktop }"
					>
						<div
							v-if="showWindowControls"
							data-tauri-drag-region
							class="-ml-1 flex w-[calc(var(--sidebar-width)-1rem)] shrink-0 items-center group-has-[[data-collapsible=icon]]/sidebar-wrapper:mr-1 group-has-[[data-collapsible=icon]]/sidebar-wrapper:w-auto"
						>
							<WindowControls />
						</div>
						<SidebarTrigger class="-ml-1" data-tour="nav.menu-button" />
						<WorkspaceMenu v-if="isDesktop" compact />
						<Teleport v-if="isDesktop && railBottomEl" :to="railBottomEl">
							<RailBottom :show-chats="showChats" :chats-unread="chatsUnread" />
						</Teleport>
						<div v-if="isDesktop" class="flex items-center">
							<button
								type="button"
								class="flex h-8 w-8 items-center justify-center rounded-md text-ink-subtle transition hover:bg-surface-hover hover:text-ink disabled:pointer-events-none disabled:opacity-40"
								:aria-label="$t('nav.sidebar.back')"
								:title="$t('nav.sidebar.back')"
								:disabled="!canBack"
								@click="navHistory.back()"
							>
								<ArrowLeft class="h-4 w-4" />
							</button>
							<button
								type="button"
								class="flex h-8 w-8 items-center justify-center rounded-md text-ink-subtle transition hover:bg-surface-hover hover:text-ink disabled:pointer-events-none disabled:opacity-40"
								:aria-label="$t('nav.sidebar.forward')"
								:title="$t('nav.sidebar.forward')"
								:disabled="!canForward"
								@click="navHistory.forward()"
							>
								<ArrowRight class="h-4 w-4" />
							</button>
						</div>
						<AddTaskModalTrigger
							class="-ml-1"
							:aria-label="$t('nav.sidebar.newTask')"
							:title="$t('nav.sidebar.newTask')"
							data-tour="nav.create-task"
						/>
						<GlobalSearch v-if="isMobile" />

						<Separator
							data-tauri-drag-region
							orientation="vertical"
							class="mr-2 h-4"
						/>

						<span
							v-if="isDesktop"
							data-tauri-drag-region
							class="truncate text-sm font-semibold"
						>
							{{ metaTitle }}
						</span>
						<Breadcrumb v-else>
							<BreadcrumbList>
								<BreadcrumbItem class="hidden md:block">
									<BreadcrumbLink>
										<router-link
											:to="
												activeWorkspace?.code
													? `/${activeWorkspace.code}/list`
													: '/list'
											"
										>
											TMGR.DEV
										</router-link>
									</BreadcrumbLink>
								</BreadcrumbItem>

								<BreadcrumbSeparator class="hidden md:block" />

								<BreadcrumbItem class="hidden md:block">
									{{ metaTitle }}
								</BreadcrumbItem>
							</BreadcrumbList>
						</Breadcrumb>

						<div
							id="page-header-actions"
							data-tauri-drag-region
							class="ml-auto flex min-w-0 flex-1 items-center justify-end gap-2"
						></div>
						<div data-tauri-drag-region class="flex items-center gap-2">
							<DesktopWorkspacePill v-if="isDesktop" />
							<button
								v-if="showAskAi"
								class="flex h-8 w-8 items-center justify-center rounded-pill text-ink-subtle transition hover:bg-surface-hover hover:text-ink"
								:class="{
									'bg-surface-hover text-ink': store.state.aiPanelOpen,
								}"
								:aria-label="$t('nav.sidebar.askAi')"
								:title="$t('nav.sidebar.askAi')"
								data-tour="nav.ask-ai"
								@click="store.commit('toggleAiPanel')"
							>
								<Sparkles class="h-4 w-4" />
							</button>
							<ActiveCursorAgents
								v-if="!isDesktop && isFeatureEnabled('cursor')"
							/>
							<HelpMenu />
							<NotificationBell v-if="!isLocalOnly" />
						</div>
					</div>
				</header>

				<div
					class="flex min-h-max flex-1 flex-col gap-4 max-sm:overflow-x-clip"
				>
					<slot />
				</div>
			</SidebarInset>
			<LocalAgentPanel
				v-if="isDesktop && isLocalWorkspace && isFeatureEnabled('ai.assistant')"
			/>
			<AiAssistantPanel
				v-else-if="
					store.getters.isLoggedIn &&
					!isLocalOnly &&
					!isLocalWorkspace &&
					isFeatureEnabled('ai.assistant')
				"
			/>
			<ModulesPicker v-if="store.getters.isLoggedIn && !isLocalOnly" />
		</SidebarMobileCloser>
	</SidebarProvider>

	<!-- Exit Workspace Confirm Dialog -->
	<Dialog v-if="isDesktop" v-model:open="showLocalDialog">
		<DialogContent class="max-w-md">
			<DialogHeader>
				<DialogTitle>{{ $t('nav.sidebar.newLocalWorkspace') }}</DialogTitle>
				<DialogDescription>
					{{ $t('nav.sidebar.localDialogDescription') }}
				</DialogDescription>
			</DialogHeader>
			<form
				class="flex flex-col gap-3"
				@submit.prevent="createLocalWorkspaceFromDialog"
			>
				<input
					v-model="localName"
					data-selectable
					autofocus
					class="h-9 rounded-md border border-input bg-background px-3 text-sm outline-hidden dark:border-input dark:bg-background"
					:placeholder="$t('nav.sidebar.localNamePlaceholder')"
				/>
				<p v-if="localError" class="text-xs text-destructive">
					{{ localError }}
				</p>
				<DialogFooter>
					<button
						type="submit"
						class="h-9 rounded-md bg-primary px-4 text-sm font-medium text-primary-foreground hover:bg-primary/90 disabled:opacity-50"
						:disabled="!localName.trim() || creatingLocal"
					>
						{{
							creatingLocal
								? $t('nav.sidebar.creating')
								: $t('common.actions.create')
						}}
					</button>
				</DialogFooter>
			</form>
		</DialogContent>
	</Dialog>

	<MoveToCloudHost v-if="isDesktop && !isLocalOnly" />
	<LocalUpgradeHost v-if="isDesktop && !isLocalOnly" />

	<Confirm
		v-if="showExitConfirm"
		:title="$t('nav.sidebar.leaveWorkspace')"
		:body="$t('nav.sidebar.leaveConfirm', { name: workspaceToExit?.name })"
		@on-ok="confirmExitWorkspace"
		@on-cancel="cancelExitWorkspace"
	/>
</template>
