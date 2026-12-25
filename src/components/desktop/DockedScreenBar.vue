<template>
	<div
		v-if="activeScreen"
		data-testid="docked-screen-bar"
		data-tauri-drag-region
		class="@container fixed top-0 right-0 z-40 flex items-center justify-between border-b border-line bg-surface px-3"
		:style="{
			left: barLeft,
			height: `${TITLEBAR_HEIGHT}px`,
		}"
	>
		<span
			data-tauri-drag-region
			class="min-w-0 truncate text-[12.5px] font-semibold text-ink-muted"
			:class="activeScreen === 'terminal' ? 'max-w-[30%]' : 'flex-1'"
			>{{ title }}</span
		>
		<div
			data-tauri-drag-region
			class="flex items-center gap-2"
			:class="terminalState ? 'min-w-0 flex-1 pl-2' : 'shrink-0'"
		>
			<ActiveTimersTop :tasks="tasks" docked />
			<DockedDecisionsTabs v-if="tabsState" :state="tabsState" />
			<DockedOutboxHeader v-if="outboxState" :state="outboxState" />
			<DockedTerminalTabs v-if="terminalState" :state="terminalState" />
			<button
				type="button"
				data-testid="docked-screen-pop-out"
				class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-2.5 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
				:disabled="popping"
				:title="$t('desktop.rail.popOut')"
				:aria-label="$t('desktop.rail.popOut')"
				@click="popOut"
			>
				<ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
				<span class="@max-[700px]:hidden">{{ $t('desktop.rail.popOut') }}</span>
			</button>
		</div>
	</div>
	<div
		v-if="activeScreen && dockedSuspended"
		data-testid="docked-suspend-backdrop"
		aria-hidden="true"
		class="fixed right-0 bottom-0 z-[35] bg-surface"
		:style="{
			left: 'var(--rail-w, 0px)',
			top: `${TITLEBAR_HEIGHT}px`,
		}"
	/>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { hasNativeTitleBar } from '@/utils/desktop';
	import { ExternalLink } from 'lucide-vue-next';
	import { computed, defineComponent, ref } from 'vue';
	import ActiveTimersTop from './ActiveTimersTop.vue';
	import DockedDecisionsTabs from './DockedDecisionsTabs.vue';
	import DockedOutboxHeader from './DockedOutboxHeader.vue';
	import DockedTerminalTabs from './DockedTerminalTabs.vue';
	import {
		activeScreen,
		decisionsTabs,
		outboxHeader,
		pendingDecisions,
		pendingOutbox,
		terminalHeader,
		terminalTitle,
	} from './rail/activeScreen';
	import { dockedSuspended } from './rail/dockedSuspend';
	import { dockedScreenTitle, TITLEBAR_HEIGHT } from './rail/railState';

	export default defineComponent({
		name: 'DockedScreenBar',
		components: {
			ActiveTimersTop,
			DockedDecisionsTabs,
			DockedOutboxHeader,
			DockedTerminalTabs,
			ExternalLink,
		},
		props: {
			tasks: { type: Array, default: () => [] },
		},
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
			const outboxState = computed(() =>
				activeScreen.value === 'outbox' && outboxHeader.value?.visible
					? outboxHeader.value
					: null,
			);
			const terminalState = computed(() =>
				activeScreen.value === 'terminal' && terminalHeader.value?.visible
					? terminalHeader.value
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
				dockedSuspended,
				tabsState,
				outboxState,
				terminalState,
				title,
				barLeft: hasNativeTitleBar()
					? 'var(--rail-w, 0px)'
					: 'max(var(--rail-w, 0px), 7rem)',
				TITLEBAR_HEIGHT,
			};
		},
	});
</script>
