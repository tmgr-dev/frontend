<template>
	<div
		v-if="activeScreen"
		data-testid="docked-screen-bar"
		data-tauri-drag-region
		class="@container fixed top-0 right-0 z-40 flex items-center justify-between border-b border-line bg-surface px-3"
		:style="{
			left: 'var(--rail-w, 0px)',
			height: `${TITLEBAR_HEIGHT}px`,
		}"
	>
		<span
			data-tauri-drag-region
			class="min-w-0 flex-1 truncate text-[12.5px] font-semibold text-ink-muted"
			>{{ title }}</span
		>
		<div class="flex shrink-0 items-center gap-2">
			<DockedDecisionsTabs v-if="tabsState" :state="tabsState" />
			<button
				type="button"
				data-testid="docked-screen-pop-out"
				class="inline-flex items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-2.5 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
				:disabled="popping"
				@click="popOut"
			>
				<ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
				{{ $t('desktop.rail.popOut') }}
			</button>
			<WindowControls v-if="showControls" />
		</div>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { hasNativeTitleBar } from '@/utils/desktop';
	import { ExternalLink } from 'lucide-vue-next';
	import { computed, defineComponent, ref } from 'vue';
	import DockedDecisionsTabs from './DockedDecisionsTabs.vue';
	import WindowControls from './WindowControls.vue';
	import {
		activeScreen,
		decisionsTabs,
		pendingDecisions,
		pendingOutbox,
		terminalTitle,
	} from './rail/activeScreen';
	import { dockedScreenTitle, TITLEBAR_HEIGHT } from './rail/railState';

	export default defineComponent({
		name: 'DockedScreenBar',
		components: { DockedDecisionsTabs, WindowControls, ExternalLink },
		setup() {
			const title = computed(() =>
				activeScreen.value
					? dockedScreenTitle(
							activeScreen.value,
							t(`desktop.rail.${activeScreen.value}`),
							{
								decisions: pendingDecisions.value,
								outbox: pendingOutbox.value,
							},
							terminalTitle.value,
						)
					: '',
			);
			const tabsState = computed(() =>
				activeScreen.value === 'decisions' && decisionsTabs.value?.visible
					? decisionsTabs.value
					: null,
			);
			const popping = ref(false);
			const popOut = async () => {
				const screen = activeScreen.value;
				if (!screen || popping.value) return;
				popping.value = true;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('screen_pop_out', { screen });
				} catch (error) {
					console.error(`Could not pop out ${screen}`, error);
				} finally {
					popping.value = false;
				}
			};
			return {
				popOut,
				popping,
				activeScreen,
				tabsState,
				title,
				showControls: !hasNativeTitleBar(),
				TITLEBAR_HEIGHT,
			};
		},
	});
</script>
