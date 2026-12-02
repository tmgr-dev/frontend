<template>
	<div
		v-if="visible"
		role="group"
		data-testid="desktop-workspace-pill"
		:aria-label="$t('desktop.workspacePill.groupLabel')"
		class="inline-flex h-[30px] shrink-0 items-center gap-0.5 rounded-full border border-line bg-surface-sunken p-0.5 dark:border-line-strong"
	>
		<button
			type="button"
			data-testid="desktop-pill-manager"
			class="inline-flex h-6 items-center gap-1.5 rounded-full bg-surface px-2 text-xs font-medium text-ink shadow-tmgr-xs transition-all hover:bg-surface hover:text-ink hover:shadow-tmgr-sm focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden sm:px-2.5"
			:title="managerTooltip"
			:aria-label="managerTooltip"
			@click="openManagerChat"
		>
			<BotMessageSquare
				class="h-3.5 w-3.5 shrink-0 text-sidebar-primary"
				aria-hidden="true"
			/>
			<span class="hidden sm:inline">{{
				$t('desktop.workspacePill.managerLabel')
			}}</span>
		</button>
		<button
			v-if="showDecisions"
			type="button"
			data-testid="desktop-pill-decisions"
			class="inline-flex h-6 items-center gap-1.5 rounded-full px-2 text-xs font-medium transition-all hover:bg-surface hover:text-ink hover:shadow-tmgr-xs focus-visible:ring-2 focus-visible:ring-amber-500/40 focus-visible:outline-hidden sm:px-2.5"
			:class="pendingDecisions > 0 ? 'text-ink' : 'text-ink-muted'"
			:title="decisionsTooltip"
			:aria-label="decisionsTooltip"
			@click="openDecisions"
		>
			<Zap
				class="h-3.5 w-3.5 shrink-0 transition-colors"
				:class="
					pendingDecisions > 0 ? 'text-amber-600 dark:text-amber-400' : ''
				"
				aria-hidden="true"
			/>
			<span class="hidden sm:inline">{{
				$t('desktop.workspacePill.decisionsLabel')
			}}</span>
			<span
				v-if="pendingDecisions > 0"
				data-testid="desktop-pill-decisions-badge"
				class="inline-flex h-4 min-w-4 items-center justify-center rounded-full border border-amber-500/30 bg-amber-500/15 px-1 text-[10.5px] leading-none font-bold text-amber-700 tabular-nums dark:border-amber-400/35 dark:bg-amber-400/15 dark:text-amber-300"
			>
				{{ pendingDecisions }}
			</span>
		</button>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { desktopPlatform, isDesktopApp } from '@/utils/desktop';
	import {
		describeAccelerator,
		shortcutConfig,
	} from '@/utils/desktopShortcuts';
	import { BotMessageSquare, Zap } from 'lucide-vue-next';
	import { computed, defineComponent, ref } from 'vue';

	const normalizeCount = (value: unknown): number =>
		typeof value === 'number' && Number.isFinite(value) && value > 0
			? Math.floor(value)
			: 0;

	const isUnixDesktop = (): boolean => {
		const platform = desktopPlatform();
		return platform === 'macos' || platform === 'linux';
	};

	export default defineComponent({
		name: 'DesktopWorkspacePill',
		components: { BotMessageSquare, Zap },
		setup() {
			const visible = computed(() => isDesktopApp());
			const showDecisions = computed(() => isUnixDesktop());
			const pendingDecisions = ref(0);

			let disposed = false;
			let unlisten: (() => void) | null = null;

			const managerTooltip = computed(() => {
				const shortcut = shortcutConfig.value.manager;
				if (shortcut?.enabled && shortcut.accelerator) {
					return t('desktop.workspacePill.managerTooltipWithShortcut', {
						shortcut: describeAccelerator(shortcut.accelerator),
					});
				}
				return t('desktop.workspacePill.managerTooltip');
			});

			const decisionsTooltip = computed(() => {
				const shortcut = shortcutConfig.value.decisions;
				if (shortcut?.enabled && shortcut.accelerator) {
					return t('desktop.workspacePill.decisionsTooltipWithShortcut', {
						shortcut: describeAccelerator(shortcut.accelerator),
					});
				}
				return t('desktop.workspacePill.decisionsTooltip');
			});

			const openTarget = async (
				target: 'manager' | 'decisions',
				errorMessage: string,
			) => {
				if (!isDesktopApp()) return;
				if (target === 'decisions' && !showDecisions.value) return;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('hotkey_open', { target });
				} catch (error) {
					console.error(errorMessage, error);
				}
			};

			const openManagerChat = () =>
				openTarget('manager', 'Could not open Manager Chat');

			const openDecisions = () =>
				openTarget('decisions', 'Could not open Decisions');

			const startDecisionsSync = async () => {
				if (!isDesktopApp() || !showDecisions.value) return;
				let receivedEvent = false;
				try {
					const { listen } = await import('@tauri-apps/api/event');
					const stop = await listen<{ count?: unknown }>(
						'decisions://changed',
						(event) => {
							receivedEvent = true;
							pendingDecisions.value = normalizeCount(event.payload?.count);
						},
					);
					if (disposed) {
						stop();
						return;
					}
					unlisten = stop;
				} catch (error) {
					console.error('Could not listen to Decisions updates', error);
				}

				if (disposed) return;

				try {
					const { invoke } = await import('@tauri-apps/api/core');
					const count = await invoke<number>('decisions_open_count');
					if (!disposed && !receivedEvent) {
						pendingDecisions.value = normalizeCount(count);
					}
				} catch {
					if (!disposed && !receivedEvent) {
						pendingDecisions.value = 0;
					}
				}
			};

			const stopDecisionsSync = () => {
				disposed = true;
				unlisten?.();
				unlisten = null;
			};

			return {
				visible,
				showDecisions,
				pendingDecisions,
				managerTooltip,
				decisionsTooltip,
				openManagerChat,
				openDecisions,
				startDecisionsSync,
				stopDecisionsSync,
			};
		},
		mounted() {
			void this.startDecisionsSync();
		},
		unmounted() {
			this.stopDecisionsSync();
		},
	});
</script>
