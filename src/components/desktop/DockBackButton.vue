<template>
	<button
		v-if="visible"
		type="button"
		class="dock-back-btn"
		data-testid="dock-back"
		:title="label"
		:aria-label="label"
		:disabled="pending"
		@click="dockBack"
	>
		<Undo2 class="dock-back-icon" aria-hidden="true" />
		<span v-if="!iconOnly">{{ label }}</span>
	</button>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { desktopPlatform, isDesktopApp } from '@/utils/desktop';
	import { isEmbedded } from '@/utils/embedded';
	import { Undo2 } from 'lucide-vue-next';
	import { computed, defineComponent, ref, type PropType } from 'vue';
	import type { DockedScreen } from './rail/railState';

	export default defineComponent({
		name: 'DockBackButton',
		components: { Undo2 },
		props: {
			screen: { type: String as PropType<DockedScreen>, required: true },
			iconOnly: { type: Boolean, default: false },
		},
		setup(props) {
			const visible =
				isDesktopApp() && desktopPlatform() === 'macos' && !isEmbedded();
			const pending = ref(false);
			const label = computed(() => t('desktop.rail.dockBack'));
			const dockBack = async () => {
				if (pending.value) return;
				pending.value = true;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('screen_dock_back', { screen: props.screen });
				} catch (error) {
					console.error(`Could not dock ${props.screen} back`, error);
				} finally {
					pending.value = false;
				}
			};
			return { visible, pending, label, dockBack };
		},
	});
</script>

<style scoped>
	.dock-back-btn {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		flex: none;
		padding: 3px 9px;
		border: 1px solid color-mix(in srgb, currentColor 28%, transparent);
		border-radius: 7px;
		background: transparent;
		color: inherit;
		font: inherit;
		font-size: 11.5px;
		line-height: 1.2;
		white-space: nowrap;
		opacity: 0.8;
		cursor: pointer;
	}
	.dock-back-btn:hover:not(:disabled) {
		opacity: 1;
		background: color-mix(in srgb, currentColor 10%, transparent);
	}
	.dock-back-btn:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.dock-back-icon {
		width: 13px;
		height: 13px;
	}
</style>
