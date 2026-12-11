<template>
	<SettingsRow
		v-if="isDesktop"
		id="desktop-terminal-warp-mode"
		v-slot="{ labelId, descriptionId }"
		:label="$t('desktop.terminal.warpModeLabel')"
		:description="
			$t('desktop.terminal.warpModeDescription', { shortcut: toggleShortcut })
		"
	>
		<Switch
			data-testid="desktop-warp-terminal-switch"
			:checked="warpEnabled"
			:aria-labelledby="labelId"
			:aria-describedby="descriptionId"
			@update:checked="onToggle"
		/>
	</SettingsRow>
</template>

<script lang="ts">
	import SettingsRow from '@/components/layouts/SettingsRow.vue';
	import { Switch } from '@/components/ui/switch';
	import {
		loadWarpInputFlag,
		saveWarpInputFlag,
		subscribeWarpInputFlag,
	} from '@/terminal/warpInput';
	import { desktopPlatform, isDesktopApp, isMacLike } from '@/utils/desktop';
	import { defineComponent, onBeforeUnmount, onMounted, ref } from 'vue';

	export default defineComponent({
		name: 'DesktopTerminalSettings',
		components: {
			SettingsRow,
			Switch,
		},
		setup() {
			const isDesktop = isDesktopApp();
			const mac = isMacLike(desktopPlatform());
			const toggleShortcut = mac ? '⌘⇧I' : 'Ctrl+Alt+Shift+I';
			const warpEnabled = ref(loadWarpInputFlag());
			let unsubscribe: (() => void) | null = null;

			onMounted(() => {
				warpEnabled.value = loadWarpInputFlag();
				unsubscribe = subscribeWarpInputFlag((enabled) => {
					warpEnabled.value = enabled;
				});
			});

			onBeforeUnmount(() => {
				unsubscribe?.();
				unsubscribe = null;
			});

			const onToggle = (value: boolean) => {
				const next = Boolean(value);
				warpEnabled.value = next;
				saveWarpInputFlag(next);
			};

			return {
				isDesktop,
				toggleShortcut,
				warpEnabled,
				onToggle,
			};
		},
	});
</script>
