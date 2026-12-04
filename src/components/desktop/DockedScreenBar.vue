<template>
	<div
		v-if="activeScreen"
		data-testid="docked-screen-bar"
		data-tauri-drag-region
		class="fixed top-0 right-0 z-30 flex items-center justify-between border-b border-line bg-surface px-3"
		:style="{
			left: 'var(--rail-w, 0px)',
			height: `${TITLEBAR_HEIGHT}px`,
		}"
	>
		<span
			data-tauri-drag-region
			class="text-[12.5px] font-semibold text-ink-muted"
			>{{ title }}</span
		>
		<WindowControls v-if="showControls" />
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { hasNativeTitleBar } from '@/utils/desktop';
	import { computed, defineComponent } from 'vue';
	import WindowControls from './WindowControls.vue';
	import { activeScreen } from './rail/activeScreen';
	import { TITLEBAR_HEIGHT } from './rail/railState';

	export default defineComponent({
		name: 'DockedScreenBar',
		components: { WindowControls },
		setup() {
			const title = computed(() =>
				activeScreen.value ? t(`desktop.rail.${activeScreen.value}`) : '',
			);
			return {
				activeScreen,
				title,
				showControls: !hasNativeTitleBar(),
				TITLEBAR_HEIGHT,
			};
		},
	});
</script>
