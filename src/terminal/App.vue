<template>
	<div class="tm-shell">
		<header
			class="tm-titlebar"
			:class="{ 'no-lights': !isMac }"
			data-tauri-drag-region
		>
			<span class="tm-title" data-tauri-drag-region>Terminal</span>
		</header>
		<TerminalScreen />
	</div>
</template>

<script lang="ts">
	import { desktopPlatform, isMacLike } from '@/utils/desktop';
	import { defineComponent } from 'vue';
	import TerminalScreen from './TerminalScreen.vue';

	export default defineComponent({
		name: 'TerminalApp',
		components: { TerminalScreen },
		computed: {
			isMac(): boolean {
				return isMacLike(desktopPlatform());
			},
		},
	});
</script>
