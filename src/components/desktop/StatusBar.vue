<template>
	<footer
		class="statusbar-offset fixed right-0 bottom-0 z-30 flex h-[var(--statusbar-h)] items-center bg-sidebar text-xs text-muted-foreground"
	>
		<div class="flex h-full min-w-0 items-center gap-1.5 px-3">
			<span
				v-if="workspace?.is_local"
				class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-2xs font-semibold text-amber-600 uppercase dark:text-amber-400"
				:title="workspace.path"
				>{{ $t('desktop.statusBar.local') }}</span
			>
			<router-link
				v-if="workspace"
				:to="`/${workspace.code}/list`"
				class="truncate hover:text-foreground"
			>
				{{ workspace.name }}
			</router-link>
			<ChevronRight v-if="workspace && title" class="h-3 w-3 shrink-0" />
			<span class="truncate text-foreground">{{ title }}</span>
		</div>

		<button
			v-if="runningTask"
			type="button"
			class="flex h-full min-w-0 items-center gap-2 rounded-md px-2 text-foreground hover:bg-muted"
			:title="runningTask.title"
			@click="openTask(runningTask)"
		>
			<span
				class="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-emerald-500"
			/>
			<span class="max-w-[260px] truncate">{{ runningTask.title }}</span>
			<span class="font-mono font-semibold text-emerald-500">
				{{ runningElapsed }}
			</span>
			<span v-if="tasks.length > 1" class="text-muted-foreground">
				+{{ tasks.length - 1 }}
			</span>
		</button>

		<div class="flex-1" />

		<component
			:is="item.command ? 'button' : 'div'"
			v-for="item in pluginItems"
			:key="`${item.pluginId}:${item.itemId}`"
			:type="item.command ? 'button' : undefined"
			:title="
				item.tooltip
					? $t('desktop.statusBar.pluginTooltip', {
							name: item.pluginName,
							tooltip: item.tooltip,
						})
					: $t('desktop.statusBar.plugin', { name: item.pluginName })
			"
			:class="[
				'flex h-full items-center px-3',
				item.command && 'hover:bg-muted hover:text-foreground',
			]"
			@click="item.command && runPluginCommand(item)"
		>
			{{ item.text }}
		</component>

		<DropdownMenu v-if="!localOnly">
			<DropdownMenuTrigger as-child>
				<button
					type="button"
					class="flex h-full items-center px-2 text-muted-foreground hover:bg-muted hover:text-foreground"
					:class="dndActive && 'text-amber-600 dark:text-amber-400'"
					:title="
						dndActive
							? $t('desktop.statusBar.dndOn')
							: $t('desktop.statusBar.dnd')
					"
				>
					<BellOff v-if="dndActive" class="h-3.5 w-3.5" />
					<Bell v-else class="h-3.5 w-3.5" />
				</button>
			</DropdownMenuTrigger>
			<DropdownMenuContent align="end">
				<DropdownMenuItem
					v-for="option in dndOptions"
					:key="option.value"
					@select="setDnd(option.value)"
				>
					<Check
						class="mr-2 h-3.5 w-3.5"
						:class="dndOption === option.value ? 'opacity-100' : 'opacity-0'"
					/>
					{{ $t(option.labelKey) }}
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>

		<div
			v-if="!localOnly"
			class="flex h-full items-center gap-1.5 px-3"
			:title="$t('desktop.statusBar.realtime', { state: connectionState })"
		>
			<span :class="['h-1.5 w-1.5 rounded-full', liveDotClass]" />
			{{ liveLabel }}
		</div>

		<button
			v-if="update.status !== 'idle'"
			type="button"
			class="flex h-full items-center gap-1.5 px-3 font-medium text-primary hover:bg-muted"
			:disabled="update.status === 'installing' || update.status === 'checking'"
			:title="$t('desktop.statusBar.restartToInstall')"
			@click="installUpdate"
		>
			<Download class="h-3.5 w-3.5" />
			{{ updateLabel }}
		</button>

		<div v-if="version" class="flex h-full items-center">
			<button
				type="button"
				:class="[
					'flex h-full items-center pl-3 hover:bg-muted hover:text-foreground',
					isDesktop ? 'pr-1' : 'pr-3',
				]"
				:title="$t('desktop.statusBar.whatsNew')"
				@click="openWhatsNew"
			>
				v{{ version }}
			</button>
			<button
				v-if="isDesktop"
				type="button"
				data-testid="statusbar-check-updates"
				class="mr-1.5 flex h-6 w-6 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-60"
				:disabled="updateCheckBusy"
				:aria-busy="updateCheckBusy ? 'true' : undefined"
				:aria-label="updateCheckTitle"
				:title="updateCheckTitle"
				@click="handleManualUpdateCheck"
			>
				<RefreshCw
					v-if="updateCheckBusy || updateFeedback === 'idle'"
					:class="['h-3 w-3', updateCheckBusy && 'animate-spin']"
				/>
				<Check
					v-else-if="updateFeedback === 'up-to-date'"
					class="h-3 w-3 text-emerald-500"
				/>
				<AlertCircle v-else class="h-3 w-3 text-destructive" />
			</button>
		</div>

		<div class="flex h-full items-center gap-0.5 px-1.5">
			<button
				v-if="aiEnabled"
				type="button"
				:title="$t('desktop.statusBar.askAi')"
				:class="[
					'flex h-6 w-7 items-center justify-center rounded-md hover:bg-muted hover:text-foreground',
					aiPanelOpen && 'bg-muted text-foreground',
				]"
				@click="toggleAi"
			>
				<Sparkles class="h-3.5 w-3.5" />
			</button>
			<ActiveCursorAgents v-if="cursorEnabled" />
		</div>
	</footer>
</template>

<script>
	import ActiveCursorAgents from '@/components/cursor/ActiveCursorAgents.vue';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import { usePusher } from '@/composable/usePusher';
	import { t } from '@/i18n';
	import { pluginHost, pluginState } from '@/pluginSystem/state';
	import router from '@/router';
	import store from '@/store';
	import { isDesktopApp } from '@/utils/desktop';
	import {
		checkForUpdateManually,
		installUpdate,
		updateState,
	} from '@/utils/desktopUpdater';
	import { dndClock, dndState, isDndActive, setDnd } from '@/utils/dnd';
	import { openTaskPreferringWindow } from '@/utils/openTaskInWorkspace';
	import { openWhatsNew } from '@/utils/whatsNewState';
	import {
		AlertCircle,
		Bell,
		BellOff,
		Check,
		ChevronRight,
		Download,
		RefreshCw,
		Sparkles,
	} from 'lucide-vue-next';
	import {
		computed,
		defineComponent,
		onBeforeUnmount,
		onMounted,
		ref,
	} from 'vue';

	const formatElapsed = (seconds) => {
		const h = Math.floor(seconds / 3600);
		const m = Math.floor((seconds % 3600) / 60);
		const s = seconds % 60;
		return [h, m, s].map((n) => String(n).padStart(2, '0')).join(':');
	};

	const DND_OPTIONS = [
		{ value: 'off', labelKey: 'desktop.statusBar.dndOptions.off' },
		{ value: '1h', labelKey: 'desktop.statusBar.dndOptions.oneHour' },
		{ value: '3h', labelKey: 'desktop.statusBar.dndOptions.threeHours' },
		{
			value: 'tomorrow',
			labelKey: 'desktop.statusBar.dndOptions.tomorrow',
		},
	];

	export default defineComponent({
		name: 'StatusBar',
		components: {
			ActiveCursorAgents,
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuItem,
			DropdownMenuTrigger,
			AlertCircle,
			Bell,
			BellOff,
			Check,
			ChevronRight,
			Download,
			RefreshCw,
			Sparkles,
		},
		props: {
			tasks: { type: Array, default: () => [] },
		},
		setup(props) {
			const isDesktop = isDesktopApp();
			const { connectionState } = usePusher();
			const now = ref(Math.floor(Date.now() / 1000));
			const version = ref('');
			const updateFeedback = ref('idle');
			let ticker = null;
			let updateFeedbackTimer = null;
			let unmounted = false;

			const clearUpdateFeedbackTimer = () => {
				if (updateFeedbackTimer) {
					clearTimeout(updateFeedbackTimer);
					updateFeedbackTimer = null;
				}
			};

			onMounted(async () => {
				ticker = setInterval(() => {
					now.value = Math.floor(Date.now() / 1000);
				}, 1000);
				try {
					const { getVersion } = await import('@tauri-apps/api/app');
					version.value = await getVersion();
				} catch {
					version.value = '';
				}
			});
			onBeforeUnmount(() => {
				unmounted = true;
				clearInterval(ticker);
				clearUpdateFeedbackTimer();
			});

			const updateCheckBusy = computed(
				() =>
					updateState.value.status === 'checking' ||
					updateState.value.status === 'installing',
			);
			const updateCheckTitle = computed(() => {
				if (updateState.value.status === 'installing')
					return t('desktop.statusBar.updating');
				if (updateState.value.status === 'checking')
					return t('desktop.statusBar.checkingForUpdates');
				if (updateFeedback.value === 'up-to-date')
					return t('desktop.statusBar.upToDate');
				if (updateFeedback.value === 'error')
					return t('desktop.statusBar.updateCheckFailed');
				return t('desktop.statusBar.checkForUpdates');
			});

			const scheduleFeedbackReset = () => {
				updateFeedbackTimer = setTimeout(() => {
					updateFeedback.value = 'idle';
					updateFeedbackTimer = null;
				}, 2500);
			};

			const handleManualUpdateCheck = async () => {
				if (updateCheckBusy.value) return;
				clearUpdateFeedbackTimer();
				updateFeedback.value = 'idle';
				try {
					const outcome = await checkForUpdateManually();
					if (unmounted) return;
					if (outcome.kind === 'up-to-date' || outcome.kind === 'error') {
						updateFeedback.value = outcome.kind;
						scheduleFeedbackReset();
					}
				} catch {
					if (unmounted) return;
					updateFeedback.value = 'error';
					scheduleFeedbackReset();
				}
			};

			const runningTask = computed(() => props.tasks[0] || null);
			const runningElapsed = computed(() => {
				const task = runningTask.value;
				if (!task) return '';
				const started = task.start_time > 0 ? now.value - task.start_time : 0;
				return formatElapsed(Math.max(0, (task.common_time || 0) + started));
			});

			const liveLabel = computed(
				() =>
					({
						connected: t('desktop.statusBar.live'),
						connecting: t('desktop.statusBar.connecting'),
						reconnecting: t('desktop.statusBar.reconnecting'),
						error: t('desktop.statusBar.offline'),
					})[connectionState.value] || t('desktop.statusBar.offline'),
			);
			const updateLabel = computed(() =>
				updateState.value.status === 'installing'
					? t('desktop.statusBar.updating')
					: updateState.value.status === 'checking'
						? t('desktop.statusBar.checkingForUpdates')
						: t('desktop.statusBar.updateTo', {
								version: updateState.value.version,
							}),
			);
			const liveDotClass = computed(() =>
				connectionState.value === 'connected'
					? 'bg-emerald-500'
					: ['connecting', 'reconnecting'].includes(connectionState.value)
						? 'bg-amber-500'
						: 'bg-muted-foreground',
			);

			return {
				localOnly: computed(() => store.getters.isLocalOnly === true),
				workspace: computed(() => store.getters.currentWorkspace),
				title: computed(() => store.state.metaTitle || ''),
				aiPanelOpen: computed(() => store.state.aiPanelOpen),
				aiEnabled: computed(() =>
					store.getters['featureToggles/isFeatureEnabled']('ai.assistant'),
				),
				cursorEnabled: computed(() =>
					store.getters['featureToggles/isFeatureEnabled']('cursor'),
				),
				toggleAi: () => store.commit('toggleAiPanel'),
				openTask: (task) =>
					openTaskPreferringWindow(
						{ taskId: task.id, workspaceId: task.workspace_id },
						store,
						router,
					),
				runningTask,
				runningElapsed,
				connectionState,
				liveLabel,
				updateLabel,
				liveDotClass,
				version,
				isDesktop,
				update: updateState,
				updateFeedback,
				updateCheckBusy,
				updateCheckTitle,
				handleManualUpdateCheck,
				installUpdate,
				openWhatsNew,
				pluginItems: computed(() => Object.values(pluginState.statusBar)),
				runPluginCommand: (item) =>
					pluginHost()
						?.runCommand(item.pluginId, item.command)
						.catch(() => undefined),
				dndOptions: DND_OPTIONS,
				dndOption: computed(() => dndState.option),
				dndActive: computed(() => isDndActive(dndClock.now)),
				setDnd,
			};
		},
	});
</script>
