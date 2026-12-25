<template>
	<AlertDialog :open="!!away" @update:open="(open) => !open && (away = null)">
		<AlertDialogContent>
			<AlertDialogHeader>
				<AlertDialogTitle>{{
					$t('desktop.tray.awayTitle', { duration: awayLabel })
				}}</AlertDialogTitle>
				<AlertDialogDescription>
					{{
						$t('desktop.tray.awayDescription', {
							since: awaySinceLabel,
							tasks: runningLabel,
						})
					}}
				</AlertDialogDescription>
			</AlertDialogHeader>
			<AlertDialogFooter>
				<AlertDialogCancel>{{ $t('desktop.tray.keepTime') }}</AlertDialogCancel>
				<AlertDialogAction @click="stopAll">{{
					$t('desktop.tray.stopTimer')
				}}</AlertDialogAction>
			</AlertDialogFooter>
		</AlertDialogContent>
	</AlertDialog>
</template>

<script>
	import {
		startTaskTimeCounter,
		stopTaskTimeCounter,
	} from '@/actions/tmgr/tasks';
	import {
		AlertDialog,
		AlertDialogAction,
		AlertDialogCancel,
		AlertDialogContent,
		AlertDialogDescription,
		AlertDialogFooter,
		AlertDialogHeader,
		AlertDialogTitle,
	} from '@/components/ui/alert-dialog';
	import { ToastAction, useToast } from '@/components/ui/toast';
	import { currentLocale, t } from '@/i18n';
	import {
		resolveTaskByKey,
		workspaceKeyPrefixes,
	} from '@/composable/useTaskKeyLinks';
	import { usePusher } from '@/composable/usePusher';
	import { pluginState } from '@/pluginSystem/state';
	import router from '@/router';
	import store from '@/store';
	import {
		buildTrayState,
		formatAway,
		loadRecent,
		pushTrayState,
		rememberRecent,
		sameTask,
		saveRecent,
		toTrayTask,
	} from '@/utils/desktopTray';
	import {
		activityEnabledFor,
		createAnnouncer,
		isActivitySupported,
		keyMatchesWorkspace,
		listActivitySuggestions,
		loadActivityConsent,
		registerActivityContext,
		resetActivitySync,
		stopActivity,
		syncActivity,
	} from '@/utils/activityHints';
	import { isDndActive, setDnd } from '@/utils/dnd';
	import { useRunner } from '@/runner/store';
	import { agentFinishedToasts, pushToast } from '@/utils/toastTriggers';
	import {
		decideGitTrack,
		loadGitTrackFolders,
		loadGitTrackMode,
		syncGitTrack,
		unwatchGitTrack,
	} from '@/utils/gitTrack';
	import { showSurface } from '@/utils/moduleSurfaces';
	import {
		completeTodayRoutine,
		createQuickTask,
		startPopoverFeed,
	} from '@/utils/popoverFeed';
	import { openTaskPreferringWindow } from '@/utils/openTaskInWorkspace';
	import {
		computed,
		defineComponent,
		h,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
	} from 'vue';

	const reloadActiveTasks = () => store.commit('incrementReloadActiveTasksKey');

	const notify = (title, body) => {
		if (
			'Notification' in window &&
			Notification.permission === 'granted' &&
			!document.hasFocus() &&
			!isDndActive()
		) {
			new Notification(title, { body });
		}
	};

	const showWindow = async () => {
		const { getCurrentWindow } = await import('@tauri-apps/api/window');
		const win = getCurrentWindow();
		await win.unminimize();
		await win.show();
		await win.setFocus();
	};

	export default defineComponent({
		name: 'DesktopTray',
		components: {
			AlertDialog,
			AlertDialogAction,
			AlertDialogCancel,
			AlertDialogContent,
			AlertDialogDescription,
			AlertDialogFooter,
			AlertDialogHeader,
			AlertDialogTitle,
		},
		props: {
			tasks: { type: Array, default: () => [] },
			timerRunning: { type: Boolean, default: true },
		},
		setup(props) {
			const pusher = usePusher();
			const { toast } = useToast();
			const isOn = (key) =>
				store.getters['featureToggles/isFeatureEnabled'](key);
			const recent = ref([]);
			const away = ref(null);
			const unlisteners = [];
			let unmounted = false;
			let feed = null;
			let userSubscription = null;
			let subscribedUserId = null;

			const pluginTraySections = () =>
				Object.values(pluginState.trayItems).map((entry) => ({
					pluginName: entry.pluginName,
					title: entry.title,
					items: entry.items,
				}));

			const sync = () => {
				const userId = store.state.user?.id;
				if (!userId) return;
				recent.value = rememberRecent(recent.value, props.tasks);
				saveRecent(userId, recent.value);
				pushTrayState({
					...buildTrayState(
						props.tasks,
						showSurface('timer.tray-recent', isOn) ? recent.value : [],
					),
					pluginSections: pluginTraySections(),
					trayTitle: pluginState.trayTitle,
				});
				feed?.refresh();
			};

			watch(() => props.tasks, sync, { deep: true });
			watch(() => showSurface('timer.tray-recent', isOn), sync);
			watch(() => [pluginState.trayItems, pluginState.trayTitle], sync, {
				deep: true,
			});

			const stopAll = async () => {
				await Promise.all(
					props.tasks.map((task) =>
						stopTaskTimeCounter(task.id, task.workspace_id),
					),
				);
			};

			const stopOne = ({ taskId, workspaceId }) =>
				stopTaskTimeCounter(taskId, workspaceId);

			const switchTo = async (target) => {
				const chosen = { id: target.taskId, workspaceId: target.workspaceId };
				await Promise.all(
					props.tasks
						.filter((task) => !sameTask(task, chosen))
						.map((task) => stopTaskTimeCounter(task.id, task.workspace_id)),
				);
				if (!props.tasks.some((task) => sameTask(task, chosen))) {
					await startTaskTimeCounter(target.taskId, target.workspaceId);
				}
			};

			const onGitBranch = async ({ key }) => {
				if (!isOn('task.countdown')) return;
				const workspaceBefore = store.getters.currentWorkspaceId;
				const found = await resolveTaskByKey(key);
				if (!found || store.getters.currentWorkspaceId !== workspaceBefore) {
					return;
				}
				const candidate = {
					...toTrayTask(found),
					workspaceId: found.workspace_id ?? workspaceBefore,
					statusType: store.getters.workspaceStatusById(found.status_id)?.type,
				};
				const decision = decideGitTrack({
					mode: loadGitTrackMode(),
					task: candidate,
					runningTasks: props.tasks,
				});
				if (decision === 'ignore') return;
				const target = {
					taskId: found.id,
					workspaceId: candidate.workspaceId,
				};
				if (decision === 'switch') {
					await switchTo(target);
					await tasksRefreshed();
					toast({
						description: t('desktop.tray.timerSwitched', { key }),
					});
					return;
				}
				const message = props.tasks.length
					? t('desktop.tray.switchTimerTo', { key })
					: t('desktop.tray.startTimerOn', { key });
				toast({
					title: message,
					duration: 30000,
					action: h(
						ToastAction,
						{
							altText: t('desktop.tray.startTimer'),
							onClick: () => switchTo(target).catch(() => reloadActiveTasks()),
						},
						() => t('desktop.tray.startTimer'),
					),
				});
				notify(message, t('desktop.tray.branchMatchBody'));
			};

			let gitQueue = Promise.resolve();
			let tasksChanged = null;
			const tasksRefreshed = () =>
				new Promise((resolve) => {
					const timer = setTimeout(resolve, 3000);
					tasksChanged = () => {
						clearTimeout(timer);
						resolve();
					};
				});
			watch(
				() => props.tasks,
				() => tasksChanged?.(),
				{ deep: true },
			);

			const safely = (action) => async (event) => {
				try {
					await action(event.payload);
				} catch (error) {
					console.error('tray action failed', error);
					reloadActiveTasks();
				}
			};

			const onPopoverQuickAdd = async ({ title }) => {
				if (!title?.trim()) return;
				try {
					await createQuickTask(store, title);
					toast({ title: t('desktop.popover.quickAddDone') });
				} catch (error) {
					console.error('popover quick add failed', error);
					toast({
						title: t('desktop.popover.quickAddFailed'),
						variant: 'destructive',
					});
				}
				sync();
			};

			const onPopoverRoutineDone = async ({ id }) => {
				try {
					await completeTodayRoutine(id);
				} finally {
					feed?.refresh();
				}
			};

			const openFromPopover = async (path) => {
				await showWindow();
				await router.push(path);
			};

			const onToastAction = async ({ kind, actionId, data }) => {
				if (kind === 'idle') {
					if (actionId === 'stop' || actionId === 'stop-at') await stopAll();
					return;
				}
				if (actionId === 'call-dismiss' && data?.callId) {
					const { recorderCallDetectDismiss } =
						await import('@/utils/meetings/recorderApi');
					await recorderCallDetectDismiss(String(data.callId)).catch(
						() => null,
					);
					return;
				}
				if (actionId === 'call-record') {
					const { recorderCallDetectDismiss, recorderStart } =
						await import('@/utils/meetings/recorderApi');
					const title = data?.appName
						? `${data.appName} — ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`
						: undefined;
					try {
						await recorderStart(title);
						if (data?.callId) {
							await recorderCallDetectDismiss(String(data.callId)).catch(
								() => null,
							);
						}
					} catch {
						await showWindow();
						await router.push('/meetings');
					}
					return;
				}
				if (actionId === 'open-task' && data?.taskId) {
					await openTaskPreferringWindow(
						{ taskId: data.taskId, workspaceId: data.workspaceId },
						store,
						router,
						showWindow,
					);
				}
			};

			const runner = useRunner();
			let knownSessions = null;
			watch(
				() => runner.sessions.value,
				(sessions) => {
					const { toasts, next } = agentFinishedToasts(
						knownSessions ?? new Map(),
						sessions,
						Date.now(),
					);
					const first = knownSessions === null;
					knownSessions = next;
					if (first) return;
					toasts.forEach((item) => void pushToast(item));
				},
				{ deep: true },
			);

			const subscribe = (userId) => {
				if (userSubscription && subscribedUserId) {
					pusher.unsubscribeHandler(
						`App.User.${subscribedUserId}`,
						userSubscription,
					);
				}
				userSubscription = null;
				subscribedUserId = userId || null;
				if (!userId) return;
				userSubscription = pusher.subscribeToUser(userId, {
					onNotificationCreated: (data) => {
						const n = data?.notification;
						if (n) notify(n.title || 'TMGR', n.message || '');
					},
				});
			};

			const activityContext = () => ({
				userId: store.state.user?.id,
				workspaceId: store.getters.currentWorkspaceId,
				timerRunning: props.timerRunning,
				modulesKnown: store.getters['featureToggles/modulesKnown'],
				sessionTimeOn:
					store.getters['featureToggles/moduleEntry']('session_time')
						?.enabled === true,
			});
			registerActivityContext(activityContext);
			const pushActivity = () =>
				syncActivity().catch((error) =>
					console.error('activity sync failed', error),
				);
			watch(
				() => JSON.stringify(activityContext()),
				() => {
					pushActivity();
					safePollActivity();
				},
			);

			const ACTIVITY_POLL_MS = 300000;
			const announceActivity = createAnnouncer();
			let activityTimer = null;
			const pollActivity = async () => {
				const { userId, workspaceId, modulesKnown, sessionTimeOn } =
					activityContext();
				if (typeof userId !== 'number' || workspaceId == null) return;
				if (!(await isActivitySupported())) return;
				const enabled = activityEnabledFor({
					consent: loadActivityConsent(userId),
					supported: true,
					mode: loadGitTrackMode(),
					folders: loadGitTrackFolders(),
					modulesKnown,
					sessionTimeOn,
				});
				if (!enabled) return;
				const [suggestions, prefixes] = await Promise.all([
					listActivitySuggestions(userId, workspaceId),
					workspaceKeyPrefixes(workspaceId),
				]);
				if (unmounted || workspaceId !== store.getters.currentWorkspaceId) {
					return;
				}
				const fresh = announceActivity(
					`${userId}:${workspaceId}`,
					suggestions.filter((item) => keyMatchesWorkspace(item.key, prefixes)),
				);
				const route = router.currentRoute.value;
				if (!fresh.length) return;
				if (route.path === '/settings' && route.query.tab === 'desktop') return;
				const title = t(
					'desktop.activity.toastTitle',
					{ n: fresh.length },
					fresh.length,
				);
				toast({
					title,
					duration: 30000,
					action: h(
						ToastAction,
						{
							altText: t('desktop.activity.toastReview'),
							onClick: () => router.push('/settings?tab=desktop'),
						},
						() => t('desktop.activity.toastReview'),
					),
				});
				notify(title, '');
			};
			const safePollActivity = () =>
				pollActivity().catch((error) =>
					console.error('activity poll failed', error),
				);

			watch(
				() => store.state.user?.id,
				(userId) => {
					if (!userId) resetActivitySync();
					recent.value = userId ? loadRecent(userId) : [];
					subscribe(userId);
					sync();
				},
				{ immediate: true },
			);

			onMounted(async () => {
				feed = startPopoverFeed({ store, recent: () => recent.value });
				const { listen } = await import('@tauri-apps/api/event');
				unlisteners.push(
					await listen('popover://quick-add', safely(onPopoverQuickAdd)),
					await listen('popover://routine-done', safely(onPopoverRoutineDone)),
					await listen('popover://open-usage', () =>
						openFromPopover('/ai-usage').catch((error) =>
							console.error('popover open-usage failed', error),
						),
					),
					await listen('popover://open-routines', () =>
						openFromPopover('/routines').catch((error) =>
							console.error('popover open-routines failed', error),
						),
					),
					await listen('popover://open-runner', () =>
						openFromPopover('/settings?tab=experimental').catch((error) =>
							console.error('popover open-runner failed', error),
						),
					),
					await listen('tray://open', ({ payload }) =>
						openTaskPreferringWindow(payload, store, router, showWindow),
					),
					await listen('tray://shortcuts', () =>
						router.push('/settings?tab=desktop'),
					),
					await listen('tray://stop', safely(stopOne)),
					await listen('tray://switch', safely(switchTo)),
					await listen('git-track://branch', (event) => {
						gitQueue = gitQueue.then(() => safely(onGitBranch)(event));
					}),
					await listen('tray://dnd', ({ payload }) => setDnd(payload)),
					await listen('toast://action', safely(onToastAction)),
					await listen('recorder://call-detected', async ({ payload }) => {
						const { pushToast } = await import('@/utils/toastTriggers');
						const { buildCallDetectedToast } =
							await import('@/utils/meetings/callDetect');
						await pushToast(
							buildCallDetectedToast(payload, {
								title: t('meetings.recorder.callDetect.prompt', {
									app: payload.appName,
								}),
								body: t('meetings.recorder.callDetect.toastBody'),
								start: t('meetings.recorder.callDetect.start'),
								dismiss: t('meetings.recorder.callDetect.dismiss'),
							}),
						);
					}),
					await listen('idle://returned', async (event) => {
						reloadActiveTasks();
						if (!props.tasks.length) return;
						away.value = event.payload;
						notify(
							t('desktop.tray.awayNotifyTitle', {
								duration: formatAway(event.payload.awaySeconds),
							}),
							t('desktop.tray.awayNotifyBody'),
						);
						await showWindow();
					}),
				);
				if ('Notification' in window && Notification.permission !== 'granted') {
					Notification.requestPermission();
				}
				if (unmounted) return;
				syncGitTrack().catch((error) =>
					console.error('git track sync failed', error),
				);
				pushActivity();
				safePollActivity();
				activityTimer = setInterval(safePollActivity, ACTIVITY_POLL_MS);
			});

			onBeforeUnmount(() => {
				unmounted = true;
				feed?.stop();
				feed = null;
				unlisteners.forEach((unlisten) => unlisten());
				subscribe(null);
				pushTrayState({ running: [], recent: [] });
				unwatchGitTrack().catch(() => {});
				if (activityTimer) clearInterval(activityTimer);
				registerActivityContext(null);
				stopActivity().catch(() => {});
			});

			const runningLabel = computed(() =>
				props.tasks.map((task) => task.title).join(', '),
			);

			return {
				away,
				awayLabel: computed(() =>
					away.value ? formatAway(away.value.awaySeconds) : '',
				),
				awaySinceLabel: computed(() =>
					away.value
						? new Date(away.value.awaySince * 1000).toLocaleTimeString(
								currentLocale(),
								{
									hour: '2-digit',
									minute: '2-digit',
								},
							)
						: '',
				),
				runningLabel,
				stopAll,
			};
		},
	});
</script>
