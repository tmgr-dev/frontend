<template>
	<router-view v-if="isQuickAddWindow" />
	<template v-else-if="isDetachedWindow">
		<alert ref="alert" />
		<router-view />
		<PagesImportDialog
			v-if="pagesImport.open"
			:key="pagesImport.key"
			:open="pagesImport.open"
			:files="pagesImport.files"
			:parent-id="pagesImport.parentId"
			:parent-title="pagesImport.parentTitle"
			:workspace-code="pagesImport.workspaceCode"
			@update:open="closePagesImport"
		/>
		<Toaster />
	</template>
	<template v-else>
		<alert ref="alert" />

		<div
			v-if="isDesktop && !$store.getters.canUseApp"
			data-tauri-drag-region
			class="fixed inset-x-0 top-0 z-50 flex h-10 items-center px-3"
		>
			<WindowControls />
		</div>

		<div class="font-sans text-ink" :key="$store.state.appRerenderKey">
			<ShellLayout v-if="isDesktop && $store.getters.canUseApp">
				<template #rail>
					<DesktopRail />
				</template>
				<CustomSidebar :active-tasks="shownActiveTasks">
					<PoppedOutPlaceholder
						v-if="embeddedScreen && isEmbeddedPopped"
						data-embedded-screen
						:screen="embeddedScreen"
					/>
					<KeepAlive>
						<EmbeddedDecisions
							v-if="embeddedScreen === 'decisions' && !isEmbeddedPopped"
							data-embedded-screen
							embedded
						/>
						<EmbeddedOutbox
							v-else-if="embeddedScreen === 'outbox' && !isEmbeddedPopped"
							data-embedded-screen
							embedded
						/>
					</KeepAlive>
					<EmbeddedManager
						v-if="mountedManager && !poppedScreens.includes('manager')"
						v-show="embeddedScreen === 'manager' && !isEmbeddedPopped"
						:data-embedded-screen="
							embeddedScreen === 'manager' && !isEmbeddedPopped ? '' : undefined
						"
						embedded
						:active="embeddedScreen === 'manager' && !isEmbeddedPopped"
					/>
					<EmbeddedTerminal
						v-if="mountedTerminal && !poppedScreens.includes('terminal')"
						v-show="embeddedScreen === 'terminal' && !isEmbeddedPopped"
						:data-embedded-screen="
							embeddedScreen === 'terminal' && !isEmbeddedPopped
								? ''
								: undefined
						"
						embedded
						:active="embeddedScreen === 'terminal' && !isEmbeddedPopped"
					/>
					<div
						v-if="!embeddedScreen && showAccountBootLoading"
						role="status"
						aria-live="polite"
						class="flex flex-1 flex-col items-center justify-center gap-3 py-24 text-ink-subtle"
					>
						<Loader2
							class="h-6 w-6 animate-spin text-brand"
							aria-hidden="true"
						/>
						<p class="text-sm font-medium">
							{{ $t('common.states.loadingAccount') }}
						</p>
					</div>
					<router-view
						v-else-if="!embeddedScreen"
						v-slot="{ Component, route }"
					>
						<SettingsLayout v-if="route.meta.settingsLayout">
							<component :is="Component" :key="routeViewKey(route)" />
						</SettingsLayout>
						<component v-else :is="Component" :key="routeViewKey(route)" />
					</router-view>
				</CustomSidebar>
				<template #statusbar>
					<StatusBar in-flow />
				</template>
			</ShellLayout>

			<div v-else class="flex min-h-screen">
				<CustomSidebar :active-tasks="shownActiveTasks">
					<div
						v-if="showAccountBootLoading"
						role="status"
						aria-live="polite"
						class="flex flex-1 flex-col items-center justify-center gap-3 py-24 text-ink-subtle"
					>
						<Loader2
							class="h-6 w-6 animate-spin text-brand"
							aria-hidden="true"
						/>
						<p class="text-sm font-medium">
							{{ $t('common.states.loadingAccount') }}
						</p>
					</div>
					<router-view v-else v-slot="{ Component, route }">
						<SettingsLayout v-if="route.meta.settingsLayout">
							<component :is="Component" :key="routeViewKey(route)" />
						</SettingsLayout>
						<component v-else :is="Component" :key="routeViewKey(route)" />
					</router-view>
				</CustomSidebar>
			</div>

			<ActiveTasks
				v-if="!(isDesktop && $store.getters.canUseApp)"
				:tasks="shownActiveTasks"
			/>
			<DesktopTray
				v-if="isDesktop && $store.getters.canUseApp"
				:tasks="shownActiveTasks"
				:timer-running="activityTimerRunning"
			/>
			<DesktopHotkeys
				v-if="isDesktop && $store.getters.canUseApp"
				:tasks="shownActiveTasks"
			/>
			<DesktopDownloads v-if="isDesktop" />
			<DesktopUpdateCheck v-if="isDesktop" />
			<DesktopAuthLinks v-if="isDesktop && !$store.getters.isLoggedIn" />

			<Transition name="fade">
				<TaskSidePanel
					v-if="showTaskFormModalWindow && !activeScreen"
					close-on-bg-click
					@close="handleModalClose"
				>
					<NewForm
						:is-modal="true"
						:key="`${$store.state.currentTaskIdForModal || 'new'}-${
							$store.state.createTaskInProjectCategoryId || 'none'
						}`"
						@close="handleModalClose"
					/>
				</TaskSidePanel>
			</Transition>
		</div>

		<DesktopWhatsNew v-if="isDesktop && isMainWindow" />
		<DemoOfferHost v-if="isDesktop && isMainWindow" />
		<GhostRunHost v-if="isDesktop && isMainWindow" />
		<DaySummaryHost v-if="isDesktop && isMainWindow" />
		<TryItPanel v-if="isDesktop && isMainWindow" />
		<PagesImportDialog
			v-if="pagesImport.open"
			:key="pagesImport.key"
			:open="pagesImport.open"
			:files="pagesImport.files"
			:parent-id="pagesImport.parentId"
			:parent-title="pagesImport.parentTitle"
			:workspace-code="pagesImport.workspaceCode"
			@update:open="closePagesImport"
		/>
		<Toaster />
		<CommandPalette
			v-if="$store.getters.canUseApp"
			@switch-workspace="changeWorkspace"
		/>
		<ConsentPanel v-if="!isDesktop || isMainWindow" />
		<TourHost v-if="!isDesktop || isMainWindow" />
		<AhaWatcher
			v-if="(!isDesktop || isMainWindow) && $store.getters.isLoggedIn"
		/>
	</template>
</template>

<script>
	import { getLaunchedTasks, getTask } from '@/actions/tmgr/tasks';
	import {
		getUserSettings,
		updateUserSettingsV2,
		userLoading,
	} from '@/actions/tmgr/user';
	import {
		getWorkspaceStatuses,
		getWorkspaces,
	} from '@/actions/tmgr/workspaces';
	import ActiveTasks from '@/components/ActiveTasks.vue';
	import DemoOfferHost from '@/components/desktop/DemoOfferHost.vue';
	import DesktopAuthLinks from '@/components/desktop/DesktopAuthLinks.vue';
	import DesktopDownloads from '@/components/desktop/DesktopDownloads.vue';
	import DesktopHotkeys from '@/components/desktop/DesktopHotkeys.vue';
	import DesktopRail from '@/components/desktop/DesktopRail.vue';
	import PoppedOutPlaceholder from '@/components/desktop/PoppedOutPlaceholder.vue';
	import {
		activeScreen,
		poppedScreens,
	} from '@/components/desktop/rail/activeScreen';
	import { isEmbeddedMainScreen } from '@/components/desktop/rail/railState';
	import DesktopTray from '@/components/desktop/DesktopTray.vue';
	import DesktopUpdateCheck from '@/components/desktop/DesktopUpdateCheck.vue';
	import DesktopWhatsNew from '@/components/desktop/DesktopWhatsNew.vue';
	import ShellLayout from '@/components/desktop/ShellLayout.vue';
	import StatusBar from '@/components/desktop/StatusBar.vue';
	import WindowControls from '@/components/desktop/WindowControls.vue';
	import Alert from '@/components/general/Alert.vue';
	import CommandPalette from '@/components/general/CommandPalette.vue';
	import CustomSidebar from '@/components/general/CustomSidebar.vue';
	import Modal from '@/components/Modal.vue';
	import DaySummaryHost from '@/components/desktop/DaySummaryHost.vue';
	import GhostRunHost from '@/components/onboarding/GhostRunHost.vue';
	import TryItPanel from '@/components/onboarding/TryItPanel.vue';
	import ConsentPanel from '@/components/privacy/ConsentPanel.vue';
	import SettingsLayout from '@/components/settings/SettingsLayout.vue';
	import TaskSidePanel from '@/components/tasks/TaskSidePanel.vue';
	import { Toaster } from '@/components/ui/toast';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import {
		installNavHistory,
		useNavHistoryInputs,
	} from '@/composable/useNavHistory';
	import {
		closePagesImport,
		pagesImportRequest,
	} from '@/composable/usePagesMarkdownIo';
	import { useDecisionActions } from '@/composable/useDecisionActions';
	import { useDecisionTaskComments } from '@/composable/useDecisionTaskComments';
	import { useRunningTimerSync } from '@/composable/useRunningTimerSync';
	import {
		startRoutineScheduler,
		stopRoutineScheduler,
	} from '@/local/routines/scheduler';
	import router from '@/router';
	import store from '@/store';
	import { desktopWindowLabel, isDesktopApp } from '@/utils/desktop';
	import { syncActiveLocalWorkspace } from '@/utils/localWorkspaceSync';
	import { installRecorderOpenRouting } from '@/utils/meetings/openRouting';
	import { visibleActiveTasks } from '@/utils/moduleSurfaces';
	import {
		NTFY_SUBSCRIBED_KEY_PREFIX,
		syncNtfySubscription,
	} from '@/utils/ntfySubscription';
	import { routeViewKey } from '@/utils/routeViewKey';
	import { isDetachedWindowLabel } from '@/utils/taskWindow';
	import { generateTaskUrl } from '@/utils/url';
	import { Loader2 } from 'lucide-vue-next';
	import {
		defineAsyncComponent,
		defineComponent,
		onBeforeUnmount,
		ref,
		watch,
	} from 'vue';
	const NewForm = defineAsyncComponent(() => import('@/pages/NewForm.vue'));
	const TourHost = defineAsyncComponent(
		() => import('@/tours/ui/TourHost.vue'),
	);
	const AhaWatcher = defineAsyncComponent(
		() => import('@/components/onboarding/AhaWatcher.vue'),
	);
	const PagesImportDialog = defineAsyncComponent(
		() => import('@/components/pages/PagesImportDialog.vue'),
	);
	const EmbeddedDecisions = defineAsyncComponent(
		() => import('@/decisions/components/App.vue'),
	);
	const EmbeddedOutbox = defineAsyncComponent(
		() => import('@/outbox/components/App.vue'),
	);
	const EmbeddedManager = defineAsyncComponent(
		() => import('@/manager/App.vue'),
	);
	const EmbeddedTerminal = defineAsyncComponent(
		() => import('@/terminal/TerminalScreen.vue'),
	);

	const DEFAULT_TRANSITION = 'fade';

	export default defineComponent({
		name: 'App',
		components: {
			PagesImportDialog,
			TourHost,
			AhaWatcher,
			Toaster,
			ConsentPanel,
			CustomSidebar,
			NewForm,
			ActiveTasks,
			DesktopAuthLinks,
			DesktopDownloads,
			DesktopHotkeys,
			DesktopRail,
			PoppedOutPlaceholder,
			EmbeddedDecisions,
			EmbeddedOutbox,
			EmbeddedManager,
			EmbeddedTerminal,
			DesktopTray,
			DesktopUpdateCheck,
			DesktopWhatsNew,
			DemoOfferHost,
			DaySummaryHost,
			GhostRunHost,
			TryItPanel,
			Modal,
			TaskSidePanel,
			Alert,
			CommandPalette,
			WindowControls,
			ShellLayout,
			StatusBar,
			SettingsLayout,
			Loader2,
		},
		setup() {
			const isExpanded = ref(true);

			if (typeof window !== 'undefined') {
				const savedState = localStorage.getItem('sidebarExpanded');
				if (savedState !== null) {
					isExpanded.value = savedState === 'true';
				}

				watch(isExpanded, (newValue) => {
					localStorage.setItem('sidebarExpanded', newValue.toString());
				});
			}

			const isDetachedWindow = isDetachedWindowLabel(desktopWindowLabel());
			if (isDesktopApp() && desktopWindowLabel() === 'main') {
				installNavHistory(router, store);
				useNavHistoryInputs();
				installRecorderOpenRouting(router);
				useDecisionTaskComments(() => store.getters.isLoggedIn);
				useDecisionActions(() => store.getters.isLoggedIn);
			}
			if (!isDetachedWindow && desktopWindowLabel() !== 'quick-add') {
				const reloadActiveTasks = () =>
					store.commit('incrementReloadActiveTasksKey');
				useRunningTimerSync({
					onEvent: reloadActiveTasks,
					onResync: reloadActiveTasks,
				});
			}
			if (!isDetachedWindow) {
				watch(
					() => store.getters.canUseApp,
					(loggedIn) =>
						loggedIn ? startRoutineScheduler() : stopRoutineScheduler(),
					{ immediate: true },
				);
				onBeforeUnmount(stopRoutineScheduler);
			}

			const mountedManager = ref(false);
			const mountedTerminal = ref(false);
			watch(
				activeScreen,
				(screen) => {
					if (screen === 'manager') mountedManager.value = true;
					if (screen === 'terminal') mountedTerminal.value = true;
				},
				{ immediate: true },
			);

			return {
				activeScreen,
				poppedScreens,
				mountedManager,
				mountedTerminal,
				routeViewKey,
				pagesImport: pagesImportRequest,
				closePagesImport,
				isDesktop: isDesktopApp(),
				isQuickAddWindow: desktopWindowLabel() === 'quick-add',
				isDetachedWindow,
				isMainWindow: desktopWindowLabel() === 'main',
			};
		},
		data() {
			return {
				prevHeight: 0,
				transitionName: DEFAULT_TRANSITION,
				activeTasks: [],
				activeTasksLoaded: false,
				activeTasksRequest: 0,
				bodyOverflow: '',
				bodyHeight: 800,
			};
		},
		computed: {
			embeddedScreen() {
				return isEmbeddedMainScreen(this.activeScreen)
					? this.activeScreen
					: null;
			},
			isEmbeddedPopped() {
				return (
					this.embeddedScreen !== null &&
					this.poppedScreens.includes(this.embeddedScreen)
				);
			},
			showAccountBootLoading() {
				return (
					this.$store.getters.isLoggedIn &&
					!this.$store.getters.isLocalOnly &&
					!this.$store.state.user?.id &&
					(userLoading.value || !this.$route.matched.length)
				);
			},
			shownActiveTasks() {
				// Running timers span workspaces: only a personal hide empties the list. A workspace with the timer off
				// (TM-1141) must not take away the stop control of a timer running in another one.
				return visibleActiveTasks(
					(key) => !this.$store.getters['featureToggles/isHiddenByMe'](key),
					this.activeTasks,
				);
			},
			activityTimerRunning() {
				return !this.activeTasksLoaded || this.activeTasks.length > 0;
			},
			activeTasksContext() {
				return `${this.$store.state.sessionGeneration}:${this.$store.state.user?.id}:${this.$store.getters.currentWorkspaceId}`;
			},
			switchOn: {
				get() {
					return this.$store.getters.isDarkTheme;
				},
				set(newValue) {
					this.$store.commit('setColorScheme', newValue ? 'dark' : 'default');
				},
			},
			showTaskFormModalWindow() {
				if (this.activeScreen) {
					return false;
				}
				const taskId = this.$store.state.currentTaskIdForModal;

				// Update browser URL when viewing a task in modal
				if (taskId && this.$route.name !== 'TasksEdit') {
					// Update URL asynchronously
					this.updateTaskModalUrl(taskId);
				}

				return (
					this.$route.name !== 'TasksEdit' &&
					(this.$store.state.currentTaskIdForModal ||
						this.$store.state.showCreatingTaskModal)
				);
			},
		},
		watch: {
			'$route.name'(to, from) {
				if (to !== from) {
					if (this.$route.meta.title) {
						this.$store.commit('setMetaTitle', this.$t(this.$route.meta.title));
						setDocumentTitle(this.$t(this.$route.meta.title));
					} else {
						this.$store.commit('setMetaTitle', '');
						setDocumentTitle();
					}
				}
			},
			activeTasksContext() {
				this.activeTasks = [];
				this.activeTasksLoaded = false;
				this.loadActiveTasks();
				if (this.$store.getters.canUseApp) {
					this.ensureWorkspacesLoaded();
				}
			},
			'$store.state.reloadActiveTasksKey'() {
				this.loadActiveTasks();
			},
			'$store.state.user': {
				handler: 'syncNtfyConnection',
				immediate: true,
			},
			'$route.params.workspace_code': {
				async handler(workspaceCode) {
					if (this.isDetachedWindow) return;
					if (workspaceCode && this.$store.getters.canUseApp) {
						// If URL has workspace code, check if it matches current workspace
						const workspaces = this.$store.state.workspaces;
						if (!workspaces || !workspaces.length) {
							await this.loadWorkspaces();
						}

						const currentWorkspaceId = this.$store.state.user?.settings?.find(
							(setting) => setting.key === 'current_workspace',
						)?.value;

						const currentWorkspace = this.$store.state.workspaces.find(
							(workspace) =>
								Number(workspace.id) === Number(currentWorkspaceId),
						);

						// Find workspace by code from URL
						const workspaceFromUrl = this.$store.state.workspaces.find(
							(workspace) => workspace.code === workspaceCode,
						);

						// If workspace from URL exists and is different from current workspace, switch to it
						if (
							workspaceFromUrl &&
							(!currentWorkspace || currentWorkspace.code !== workspaceCode)
						) {
							console.log(
								`Switching workspace from ${currentWorkspace?.code} to ${workspaceCode}`,
							);
							await this.changeWorkspace(workspaceFromUrl);
						}
					}
				},
				immediate: true,
			},
		},
		methods: {
			handleNtfyStorage(event) {
				if (event.key?.startsWith(NTFY_SUBSCRIBED_KEY_PREFIX)) {
					this.syncNtfyConnection();
				}
			},
			syncNtfyConnection() {
				const { getters, state } = this.$store;
				const allowed =
					getters.isLoggedIn &&
					!getters.isLocalOnly &&
					!this.isQuickAddWindow &&
					!this.isDetachedWindow;
				const userId = syncNtfySubscription({
					client: getters.getPusherBeamsClient,
					storage: localStorage,
					connectedUserId: getters.getPusherBeamsUserId,
					userId: allowed ? state.user?.id : null,
					tokenProvider: getters.getPusherTokenProvider,
				});
				if (userId !== (getters.getPusherBeamsUserId || null)) {
					this.$store.commit('setPusherBeamsUserId', userId);
				}
			},
			beforeLeave(element) {
				this.prevHeight = getComputedStyle(element).height;
			},
			enter(element) {
				const { height } = getComputedStyle(element);

				element.style.height = this.prevHeight;

				setTimeout(() => {
					element.style.height = height;
				});
			},
			afterEnter(element) {
				element.style.height = 'auto';
			},
			async loadActiveTasks() {
				const request = ++this.activeTasksRequest;
				const userId = this.$store.state.user?.id;
				const workspaceId = this.$store.getters.currentWorkspaceId;
				const generation = this.$store.state.sessionGeneration;
				if (!userId) {
					this.activeTasks = [];
					return;
				}
				const current = () =>
					request === this.activeTasksRequest &&
					userId === this.$store.state.user?.id &&
					workspaceId === this.$store.getters.currentWorkspaceId &&
					generation === this.$store.state.sessionGeneration;
				try {
					const tasks = await getLaunchedTasks();
					if (current()) {
						this.activeTasks = tasks || [];
						this.activeTasksLoaded = true;
					}
				} catch (error) {
					console.error('Error loading active tasks:', error);
				}
			},
			handleNewTask() {
				this.$store.commit('setShowCreatingTaskModal');
			},
			initBodyHeight() {
				setTimeout(() => {
					try {
						this.bodyHeight = this.getBodyHeight();
					} catch (e) {
						setTimeout(() => (this.bodyHeight = this.getBodyHeight()), 1000);
					}
				}, 500);
			},
			getBodyHeight() {
				return (
					this.getOffsetHeightOfElement('body') +
					30 -
					this.getOffsetHeightOfElement('[role=toolbar]') -
					this.getOffsetHeightOfElement('nav')
				);
			},
			getOffsetHeightOfElement(selector) {
				const el = document.querySelector(selector);
				if (!el) {
					return 0;
				}
				return el.offsetHeight;
			},
			ensureWorkspacesLoaded() {
				if (
					!this.$store.state.workspaces ||
					this.$store.state.workspaces.length === 0
				) {
					this.$store.dispatch('loadWorkspaces');
				}
			},
			async updateTaskModalUrl(taskId) {
				try {
					// Ensure workspaces are loaded
					let workspaces = this.$store.state.workspaces;
					if (!workspaces || !workspaces.length) {
						workspaces = await getWorkspaces();
						this.$store.commit('setWorkspaces', workspaces);
					}

					// Get current workspace ID and ensure it's a number
					const currentWorkspaceId = Number(
						this.$store.state.user?.settings?.find(
							(setting) => setting.key === 'current_workspace',
						)?.value,
					);

					// Find workspace by ID, converting workspace.id to number for comparison
					const currentWorkspace = workspaces.find(
						(workspace) => Number(workspace.id) === currentWorkspaceId,
					);

					if (!currentWorkspace) {
						console.error(
							'Current workspace not found. Available workspaces:',
							workspaces,
							'Current workspace ID:',
							currentWorkspaceId,
						);
						return;
					}

					// Fetch task data directly from API
					const task = await getTask(taskId);
					const category =
						task?.category && typeof task.category === 'object'
							? task.category
							: null;

					// Generate the proper URL with workspace code
					const newPath = generateTaskUrl(taskId, currentWorkspace, category);
					const currentPath = window.location.pathname;

					// Only update if the URL isn't already set to this task and the URL is valid
					if (newPath && newPath !== '/' && currentPath !== newPath) {
						// Use replaceState instead of pushState to avoid adding new history entries
						history.replaceState({}, '', newPath);
						this.$store.state.urlManuallyChanged = true;
					}
				} catch (error) {
					console.error('Error updating task modal URL:', error);
				}
			},
			handleModalClose() {
				// The modal swapped the URL behind the router; the route still
				// holds the page underneath it.
				if (this.$store.state.urlManuallyChanged) {
					history.replaceState(
						history.state,
						'',
						this.$router.resolve(this.$route.fullPath).href,
					);
				}

				// Close the modal
				this.$store.commit('closeTaskModal');
			},
			async loadWorkspaces() {
				try {
					const workspaces = await getWorkspaces();
					this.$store.commit('setWorkspaces', workspaces);
					return workspaces;
				} catch (error) {
					console.error('Error loading workspaces:', error);
					return [];
				}
			},
			async changeWorkspace(workspace) {
				try {
					// Get current user settings
					const settings = this.$store.state.user?.settings || [];

					// Find the current workspace setting
					const workspaceSetting = settings.find(
						(setting) => setting.key === 'current_workspace',
					);

					if (workspaceSetting) {
						let nextWorkspacePath = null;
						const currentPath = window.location.pathname;
						const pathParts = currentPath.split('/');

						// Check if current page is workspace-independent (like /routines, /settings, /profile)
						const workspaceIndependentPages = [
							'routines',
							'settings',
							'profile',
						];
						const isWorkspaceIndependent = workspaceIndependentPages.some(
							(page) => currentPath.includes(`/${page}`),
						);

						if (
							!isWorkspaceIndependent &&
							pathParts.length > 1 &&
							pathParts[1]
						) {
							// Replace the workspace code in the URL for workspace-aware pages only
							pathParts[1] = workspace.code;
							nextWorkspacePath = pathParts.join('/');
						}
						// For workspace-independent pages, don't change the URL at all

						if (workspace.is_local) {
							// local/install.ts activates it and keeps the server default untouched.
							const updatedSettings = settings
								.filter((setting) => setting.key === 'current_workspace')
								.map((setting) => ({ id: setting.id, value: workspace.id }));
							const updatedUser = await updateUserSettingsV2(updatedSettings);
							this.$store.commit('setUser', updatedUser);
						} else {
							await syncActiveLocalWorkspace(workspace.id);
						}

						this.$store.commit('updateUserWorkspaceSetting', {
							workspaceId: workspace.id,
						});

						if (nextWorkspacePath) {
							await this.$router.replace(nextWorkspacePath);
						}

						// Update the meta title if needed
						if (this.$route.meta.title) {
							this.$store.commit(
								'setMetaTitle',
								this.$t(this.$route.meta.title),
							);
							setDocumentTitle(this.$t(this.$route.meta.title));
						}

						// Force UI components to update by triggering an app rerender
						this.$store.commit('rerenderApp');

						console.log('Workspace successfully changed to:', workspace.name);
					}
				} catch (error) {
					console.error('Error changing workspace:', error);
				}
			},
			getCurrentWorkspaceIndex() {
				const workspaces = this.$store.state.workspaces;
				if (!workspaces || !workspaces.length) return -1;

				const currentWorkspaceId = this.$store.state.user?.settings?.find(
					(setting) => setting.key === 'current_workspace',
				)?.value;

				return workspaces.findIndex(
					(workspace) => Number(workspace.id) === Number(currentWorkspaceId),
				);
			},
			handleWorkspaceHotkeys(event) {
				if (!this.$store.getters.canUseApp) return;

				const workspaces = this.$store.state.workspaces;
				if (!workspaces || !workspaces.length) return;

				const isCtrlOrCmd = event.ctrlKey || event.metaKey;

				if (
					isCtrlOrCmd &&
					event.altKey &&
					(event.key === 'ArrowRight' || event.key === 'ArrowLeft')
				) {
					event.preventDefault();

					const currentIndex = this.getCurrentWorkspaceIndex();
					if (currentIndex === -1) return;

					let targetIndex;
					if (event.key === 'ArrowRight') {
						targetIndex = (currentIndex + 1) % workspaces.length;
					} else {
						targetIndex =
							currentIndex === 0 ? workspaces.length - 1 : currentIndex - 1;
					}

					this.changeWorkspace(workspaces[targetIndex]);
				} else if (isCtrlOrCmd && /^[1-9]$/.test(event.key)) {
					event.preventDefault();

					const workspaceIndex = parseInt(event.key) - 1;
					if (workspaceIndex < workspaces.length) {
						this.changeWorkspace(workspaces[workspaceIndex]);
					}
				}
			},
		},
		async created() {
			// user starts as {} (truthy!) — gate on a real loaded user, otherwise
			// guests fire authenticated calls, catch 401s, and the interceptor's
			// hardLogout() yanks the router away from OAuth callback pages
			// mid-exchange (mobile lost that race on every social login).
			if (store.state.user?.id) {
				if (!store.state.workspaces || !store.state.workspaces.length) {
					await this.loadWorkspaces();
				}
				const workspaceFromUrl = store.state.workspaces.find(
					(workspace) => workspace.code === this.$route.params.workspace_code,
				);
				if (workspaceFromUrl) {
					this.$store.commit('updateUserWorkspaceSetting', {
						workspaceId: workspaceFromUrl.id,
					});
					await syncActiveLocalWorkspace(workspaceFromUrl.id);
				}
				await Promise.all([getUserSettings(), getWorkspaceStatuses()]);
			}

			this.$router.beforeEach((to, from, next) => {
				let routeTransitionName =
					to.meta.transitionName || from.meta.transitionName;

				if (routeTransitionName === 'slide') {
					const toDepth = to.path.split('/').length;
					const fromDepth = from.path.split('/').length;
					routeTransitionName =
						toDepth < fromDepth ? 'slide-right' : 'slide-left';
				}

				this.transitionName = routeTransitionName || DEFAULT_TRANSITION;

				if (to.name !== from.name) {
					if (
						to.meta.title &&
						!to.name?.includes('TasksList') &&
						!to.name?.includes('WorkspaceTasksList')
					) {
						this.$store.commit('setMetaTitle', this.$t(to.meta.title));
						setDocumentTitle(this.$t(to.meta.title));
					} else if (
						!to.name?.includes('TasksList') &&
						!to.name?.includes('WorkspaceTasksList')
					) {
						this.$store.commit('setMetaTitle', '');
						setDocumentTitle();
					}
				}

				next();
			});
		},
		mounted() {
			this.initBodyHeight();
			// Guests must not fire authenticated calls: the 401 would trigger the
			// interceptor's hardLogout() and yank the router off a social OAuth
			// callback page before the code exchange completes.
			if (this.$store.getters.canUseApp) {
				this.ensureWorkspacesLoaded();
			}
			if (!this.isDetachedWindow) {
				window.addEventListener('keydown', this.handleWorkspaceHotkeys);
			}
			window.addEventListener('storage', this.handleNtfyStorage);
		},
		beforeUnmount() {
			window.removeEventListener('keydown', this.handleWorkspaceHotkeys);
			window.removeEventListener('storage', this.handleNtfyStorage);
		},
	});
</script>

<style lang="scss" src="@/assets/styles/pre-tailwind.scss"></style>
<style src="@/assets/styles/tailwind.css"></style>
<style lang="scss" src="@/assets/styles/index.scss"></style>
