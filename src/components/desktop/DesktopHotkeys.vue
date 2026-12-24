<template>
	<span class="hidden" />
	<AlertDialog
		:open="!!pendingConfirm"
		@update:open="(open) => !open && cancelConfirm()"
	>
		<AlertDialogContent>
			<AlertDialogHeader>
				<AlertDialogTitle>
					{{
						$t('desktop.hotkeys.confirmTitle', {
							pluginName: pendingConfirm?.pluginName,
							commandTitle: pendingConfirm?.commandTitle,
						})
					}}
				</AlertDialogTitle>
				<AlertDialogDescription v-if="pendingConfirmParams.length">
					<span
						v-for="param in pendingConfirmParams"
						:key="param.key"
						class="block truncate"
					>
						{{ param.key }}: {{ param.value }}
					</span>
				</AlertDialogDescription>
			</AlertDialogHeader>
			<AlertDialogFooter>
				<AlertDialogCancel @click="cancelConfirm">{{
					$t('common.actions.cancel')
				}}</AlertDialogCancel>
				<Button variant="outline" size="sm" @click="confirmOnce">{{
					$t('desktop.hotkeys.allowOnce')
				}}</Button>
				<AlertDialogAction @click="confirmAlways">{{
					$t('desktop.hotkeys.always')
				}}</AlertDialogAction>
			</AlertDialogFooter>
		</AlertDialogContent>
	</AlertDialog>
</template>

<script>
	import { getPage } from '@/actions/tmgr/pages';
	import {
		startTaskTimeCounter,
		stopTaskTimeCounter,
	} from '@/actions/tmgr/tasks';
	import { getWorkspaces } from '@/actions/tmgr/workspaces';
	import { activeScreen } from '@/components/desktop/rail/activeScreen';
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
	import { Button } from '@/components/ui/button';
	import { toast } from '@/components/ui/toast';
	import { t } from '@/i18n';
	import {
		bootSystemVoice,
		reportSystemVoiceActionResult,
		subscribeSystemVoiceActionRequests,
	} from '@/manager/stt/systemVoice';
	import { executeVoiceAction } from '@/manager/stt/voiceActionRouter';
	import $axios from '@/plugins/axios';
	import { pluginsReady } from '@/pluginSystem/app';
	import { storageIdOf } from '@/pluginSystem/host';
	import { pluginHost, pluginState } from '@/pluginSystem/state';
	import { deepLinkConsentStore } from '@/pluginSystem/storage';
	import router from '@/router';
	import store from '@/store';
	import { deadlineGuard, toAppLink } from '@/utils/appLinks';
	import {
		desktopPlatform,
		pluginWindowsUnavailable,
		supportsPluginWindows,
	} from '@/utils/desktop';
	import {
		createRecentUrlGuard,
		parseDeepLink,
		registerShortcuts,
		shortcutConfig,
		shortcutStatus,
		trayHotkeys,
	} from '@/utils/desktopShortcuts';
	import { loadRecent } from '@/utils/desktopTray';
	import { showSurface } from '@/utils/moduleSurfaces';
	import { openAppPath } from '@/utils/openDesktopLink';
	import { openPageLink } from '@/utils/openPageLink';
	import { isOnTaskListOrBoard } from '@/utils/openTaskInWorkspace';
	import { openTaskLink, taskLinkFailureMessage } from '@/utils/openTaskLink';
	import { focusPageWindow } from '@/utils/pageWindow';
	import {
		OPEN_APP_LINK_EVENT,
		OPEN_CHAT_LINK_ACK_EVENT,
		OPEN_CHAT_LINK_EVENT,
	} from '@/utils/taskLinkClicks';
	import { focusTaskWindow, openTaskWindow } from '@/utils/taskWindow';
	import {
		computed,
		defineComponent,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
	} from 'vue';

	const DEEP_LINK_TIMEOUT_MS = 10_000;
	const MAX_PARAM_VALUE_DISPLAY = 60;

	const showMainWindow = async () => {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			await invoke('screen_show', { screen: 'tasks' });
			activeScreen.value = null;
		} catch {}
		const { getCurrentWindow } = await import('@tauri-apps/api/window');
		const win = getCurrentWindow();
		await win.show();
		await win.setFocus();
	};

	const cantOpenLink = () =>
		toast({ title: t('desktop.hotkeys.cantOpenLink'), variant: 'destructive' });

	/** Module-scoped: a remount of this component must not run the cold-start link a second time. */
	let coldStartHandled = false;
	/** Module-scoped like `coldStartHandled`: getCurrent() and onOpenUrl may both deliver the same URL. */
	const isRecentDuplicateUrl = createRecentUrlGuard();

	const openQuickAdd = async (extra = {}) => {
		const { invoke } = await import('@tauri-apps/api/core');
		await invoke('open_quick_add', {
			payload: { workspaceId: store.getters.currentWorkspaceId, ...extra },
		});
	};

	export default defineComponent({
		name: 'DesktopHotkeys',
		components: {
			AlertDialog,
			AlertDialogAction,
			AlertDialogCancel,
			AlertDialogContent,
			AlertDialogDescription,
			AlertDialogFooter,
			AlertDialogHeader,
			AlertDialogTitle,
			Button,
		},
		props: {
			tasks: { type: Array, default: () => [] },
		},
		setup(props) {
			const isOn = (key) =>
				store.getters['featureToggles/isFeatureEnabled'](key);
			let registered = [];
			let unlistenDeepLink = null;
			let unlistenAppLink = null;
			let unlistenChatLink = null;
			let unlistenVoiceAction = null;
			let unmounted = false;
			const pendingConfirm = ref(null);

			const toggleTimer = async () => {
				// Stopping a running timer never depends on the current workspace's timer module (TM-1141).
				if (props.tasks.length) {
					await Promise.all(
						props.tasks.map((task) =>
							stopTaskTimeCounter(task.id, task.workspace_id),
						),
					);
					return;
				}
				if (!showSurface('timer.hotkey', isOn)) return;
				const last = loadRecent(store.state.user?.id)[0];
				if (last) await startTaskTimeCounter(last.id, last.workspaceId);
			};

			const captureScreenshot = async () => {
				const { invoke } = await import('@tauri-apps/api/core');
				const path = await invoke('capture_screenshot');
				if (path) await openQuickAdd({ screenshot: path });
			};

			const captureSelection = async () => {
				const { invoke } = await import('@tauri-apps/api/core');
				try {
					const text = await invoke('capture_selection');
					await openQuickAdd(text ? { text } : {});
				} catch (error) {
					await openQuickAdd({ error: String(error) });
				}
			};

			const openWindow = async (target) => {
				const { invoke } = await import('@tauri-apps/api/core');
				await invoke('hotkey_open', { target });
			};

			const handlers = {
				quickAdd: () => openQuickAdd(),
				timer: toggleTimer,
				screenshot: captureScreenshot,
				selection: captureSelection,
				manager: () => openWindow('manager'),
				decisions: () => openWindow('decisions'),
				terminal: () => openWindow('terminal'),
			};

			const register = async (config) => {
				const shortcuts = await import('@tauri-apps/plugin-global-shortcut');
				const result = await registerShortcuts(shortcuts, config, (action) => {
					Promise.resolve(handlers[action]()).catch((error) =>
						console.error(`shortcut ${action} failed`, error),
					);
				});
				registered = result.registered;
				shortcutStatus.value = result.status;
				const { invoke } = await import('@tauri-apps/api/core');
				await invoke(
					'hotkeys_update',
					trayHotkeys(config, result.status),
				).catch((error) => console.error('hotkeys_update failed', error));
			};

			/** Captured right when a link is accepted, before any await: the run and workspace it is good for. */
			const capturedExpectation = (pluginId) => ({
				generation: pluginHost()?.generationOf(pluginId) ?? null,
				workspaceId: pluginHost()?.currentWorkspaceId() ?? null,
			});

			const openViewLink = async (link) => {
				const view = pluginHost()?.deepLinkView(link.pluginId, link.viewId);
				if (!view) return cantOpenLink();
				if (view.ui && !supportsPluginWindows()) {
					return toast({
						title: pluginWindowsUnavailable(),
						variant: 'destructive',
					});
				}
				const expected = capturedExpectation(link.pluginId);
				await showMainWindow();
				const result = await pluginHost()?.openDeepLinkView(
					link.pluginId,
					link.viewId,
					link.params,
					expected,
				);
				if (!result) return cantOpenLink();
				if (result.view.ui) return;
				await router.push({
					name: 'WorkspacePluginPage',
					params: {
						workspace_code: store.getters.currentWorkspace?.code,
						pluginId: link.pluginId,
						viewId: link.viewId,
					},
					query: link.params,
				});
			};

			/** Re-validates the run and workspace inside the host, right before it runs the command. */
			const runCommandLink = async (link, expected) => {
				try {
					const ran = await pluginHost()?.runDeepLinkCommand(
						link.pluginId,
						link.commandId,
						link.params,
						expected,
					);
					if (!ran) cantOpenLink();
				} catch (error) {
					console.error('deep link command failed', error);
				}
			};

			const cancelConfirm = () => {
				pendingConfirm.value = null;
			};

			const confirmOnce = async () => {
				const confirm = pendingConfirm.value;
				pendingConfirm.value = null;
				if (confirm) {
					await runCommandLink(confirm.link, {
						generation: confirm.generation,
						workspaceId: confirm.workspaceId,
					});
				}
			};

			const confirmAlways = async () => {
				const confirm = pendingConfirm.value;
				pendingConfirm.value = null;
				if (!confirm) return;
				deepLinkConsentStore.remember(
					confirm.storageId,
					confirm.link.commandId,
					confirm.version,
				);
				await runCommandLink(confirm.link, {
					generation: confirm.generation,
					workspaceId: confirm.workspaceId,
				});
			};

			const openCommandLink = async (link) => {
				// A second command link while a dialog is open is ignored: not queued, not swapped in.
				if (pendingConfirm.value) return;
				const command = pluginHost()?.deepLinkCommand(
					link.pluginId,
					link.commandId,
				);
				if (!command) return cantOpenLink();
				const entry = pluginState.plugins[link.pluginId];
				const storageId = entry ? storageIdOf(entry) : link.pluginId;
				const version = entry?.manifest.version ?? '';
				const expected = capturedExpectation(link.pluginId);
				if (deepLinkConsentStore.has(storageId, link.commandId, version)) {
					return runCommandLink(link, expected);
				}
				// Set before the await below: a link arriving during it must see the dialog already open.
				pendingConfirm.value = {
					link,
					pluginName: entry?.manifest.name ?? link.pluginId,
					commandTitle: command.title,
					storageId,
					version,
					generation: expected.generation,
					workspaceId: expected.workspaceId,
				};
				await showMainWindow();
			};

			const openLinks = async (
				urls,
				dedupe = true,
				fallback = false,
				deadline = null,
			) => {
				const guard = deadlineGuard(deadline);
				const url = (urls || []).find((u) => {
					const parsed = parseDeepLink(u);
					return parsed && parsed.type !== 'auth';
				});
				if (!url || (dedupe && isRecentDuplicateUrl(url))) return false;
				const link = parseDeepLink(url);
				if (
					fallback &&
					link.type !== 'task' &&
					link.type !== 'open' &&
					link.type !== 'page'
				)
					return false;
				if (link.type === 'task') {
					const result = await openTaskLink(
						{ workspaceCode: link.workspaceCode ?? null, taskId: link.taskId },
						{
							loadWorkspaces: async () => {
								if (!store.state.workspaces?.length) {
									store.commit('setWorkspaces', await getWorkspaces());
								}
								return store.state.workspaces || [];
							},
							currentWorkspaceId: () => store.getters.currentWorkspaceId,
							fetchTask: (taskId, workspaceId) =>
								$axios.get(`tasks/${taskId}`, {
									headers: { 'X-Workspace-Id': String(workspaceId) },
								}),
							focusTaskWindow: guard(focusTaskWindow),
							openTaskWindow: guard(openTaskWindow),
							preferTaskWindow: () =>
								!isOnTaskListOrBoard(
									router.currentRoute?.value,
									activeScreen.value,
								),
							showMain: guard(showMainWindow),
							navigate: guard((path) => router.push(path)),
							openModal: guard((taskId) => {
								if (activeScreen.value) return;
								store.commit('setCurrentTaskIdForModal', taskId);
							}),
						},
					);
					if (!result.ok && !fallback) {
						await showMainWindow();
						toast({
							title: taskLinkFailureMessage(result.reason),
							variant: 'destructive',
						});
					}
					return result.ok;
				}
				if (link.type === 'open') {
					const opened = await openAppPath(link, {
						resolve: (p) => router.resolve(p),
						loadWorkspaces: async () => {
							if (!store.state.workspaces?.length) {
								store.commit('setWorkspaces', await getWorkspaces());
							}
							return store.state.workspaces || [];
						},
						isLocalOnly: () => store.getters.isLocalOnly,
						showMain: fallback ? async () => undefined : showMainWindow,
						navigate: guard((path) => router.push(path)),
						notify: (title) => {
							if (!fallback) toast({ title, variant: 'destructive' });
						},
					});
					if (fallback && opened) await guard(showMainWindow)();
					return opened;
				}
				if (link.type === 'page') {
					const opened = await openPageLink(link, {
						loadWorkspaces: async () => {
							if (!store.state.workspaces?.length) {
								store.commit('setWorkspaces', await getWorkspaces());
							}
							return store.state.workspaces || [];
						},
						currentWorkspaceId: () => store.getters.currentWorkspaceId,
						resolvePageId: async (slug) => (await getPage(slug)).id,
						focusPageWindow,
						showMain: fallback ? async () => undefined : showMainWindow,
						navigate: guard((path) => router.push(path)),
					}).catch(() => false);
					if (!opened && !fallback) cantOpenLink();
					return opened;
				}
				const ready = await Promise.race([
					pluginsReady().then(() => true),
					new Promise((resolve) =>
						setTimeout(() => resolve(false), DEEP_LINK_TIMEOUT_MS),
					),
				]);
				if (!ready) return cantOpenLink();
				if (link.type === 'view') return openViewLink(link);
				return openCommandLink(link);
			};

			watch(shortcutConfig, register, { deep: true });

			onMounted(async () => {
				void bootSystemVoice();
				if (desktopPlatform() === 'macos') {
					unlistenVoiceAction = await subscribeSystemVoiceActionRequests(
						async (req) => {
							try {
								const result = await executeVoiceAction(
									req.transcript,
									req.defaultPage,
								);
								await reportSystemVoiceActionResult(
									req.id,
									result.ok,
									result.message,
								);
							} catch (err) {
								const msg =
									err instanceof Error ? err.message : 'Voice action failed';
								await reportSystemVoiceActionResult(req.id, false, msg).catch(
									() => {},
								);
							}
						},
					).catch(() => null);
					if (unmounted) unlistenVoiceAction?.();
				}
				await register(shortcutConfig.value);
				const deepLink = await import('@tauri-apps/plugin-deep-link');
				unlistenDeepLink = await deepLink.onOpenUrl(openLinks);
				const { listen, emit } = await import('@tauri-apps/api/event');
				unlistenAppLink = await listen(OPEN_APP_LINK_EVENT, (event) =>
					openLinks([event.payload], false),
				);
				unlistenChatLink = await listen(OPEN_CHAT_LINK_EVENT, async (event) => {
					const { id, url, deadline } = event.payload;
					const target = toAppLink(url);
					let ok = false;
					if (target) {
						try {
							ok = (await openLinks([target], false, true, deadline)) === true;
						} catch {
							ok = false;
						}
					}
					await emit(OPEN_CHAT_LINK_ACK_EVENT, { id, ok });
				});
				if (unmounted) unlistenChatLink();
				if (!coldStartHandled) {
					coldStartHandled = true;
					openLinks(await deepLink.getCurrent());
				}
			});

			onBeforeUnmount(async () => {
				unmounted = true;
				unlistenDeepLink?.();
				unlistenAppLink?.();
				unlistenChatLink?.();
				unlistenVoiceAction?.();
				if (registered.length) {
					const shortcuts = await import('@tauri-apps/plugin-global-shortcut');
					await shortcuts.unregister(registered).catch(() => {});
				}
			});

			const pendingConfirmParams = computed(() =>
				Object.entries(pendingConfirm.value?.link.params ?? {}).map(
					([key, value]) => ({
						key,
						value:
							value.length > MAX_PARAM_VALUE_DISPLAY
								? `${value.slice(0, MAX_PARAM_VALUE_DISPLAY)}…`
								: value,
					}),
				),
			);

			return {
				pendingConfirm,
				pendingConfirmParams,
				cancelConfirm,
				confirmOnce,
				confirmAlways,
			};
		},
	});
</script>
