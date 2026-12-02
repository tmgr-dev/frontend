<template>
	<button
		v-if="visible"
		type="button"
		data-testid="manager-chat-button"
		class="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border border-sidebar-primary/25 bg-sidebar-primary/10 px-2 text-xs font-medium text-sidebar-primary transition-colors hover:border-sidebar-primary/40 hover:bg-sidebar-primary/15 focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden sm:px-2.5 dark:border-sidebar-primary/30 dark:bg-sidebar-primary/15 dark:hover:border-sidebar-primary/50 dark:hover:bg-sidebar-primary/25"
		:title="tooltip"
		:aria-label="tooltip"
		@click="openManagerChat"
	>
		<BotMessageSquare class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
		<span class="hidden sm:inline">{{
			$t('desktop.managerButton.label')
		}}</span>
	</button>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { isDesktopApp } from '@/utils/desktop';
	import {
		describeAccelerator,
		shortcutConfig,
	} from '@/utils/desktopShortcuts';
	import { BotMessageSquare } from 'lucide-vue-next';
	import { computed, defineComponent } from 'vue';

	export default defineComponent({
		name: 'ManagerChatButton',
		components: { BotMessageSquare },
		setup() {
			const visible = computed(() => isDesktopApp());

			const tooltip = computed(() => {
				const shortcut = shortcutConfig.value.manager;
				if (shortcut?.enabled && shortcut.accelerator) {
					return t('desktop.managerButton.tooltipWithShortcut', {
						shortcut: describeAccelerator(shortcut.accelerator),
					});
				}
				return t('desktop.managerButton.tooltip');
			});

			const openManagerChat = async () => {
				if (!isDesktopApp()) return;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('hotkey_open', { target: 'manager' });
				} catch (error) {
					console.error('Could not open Manager Chat', error);
				}
			};

			return { visible, tooltip, openManagerChat };
		},
	});
</script>
