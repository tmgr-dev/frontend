<template>
	<div
		role="tablist"
		data-testid="docked-decisions-tabs"
		class="flex shrink-0 items-center gap-1"
	>
		<button
			v-for="tab in tabs"
			:key="tab.key"
			type="button"
			role="tab"
			:data-testid="`docked-decisions-tab-${tab.key}`"
			:aria-selected="tab.key === state.tab ? 'true' : 'false'"
			class="inline-flex items-center gap-1.5 rounded-lg border border-line px-2.5 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
			:class="
				tab.key === state.tab ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'
			"
			@click="select(tab.key)"
		>
			{{ tab.label }}
			<span
				v-if="tab.count > 0"
				class="rounded-full bg-line px-1.5 text-[10px] leading-4 font-semibold text-ink-muted tabular-nums @max-[828px]:hidden"
				>{{ tab.count }}</span
			>
			<kbd
				v-if="tab.hint"
				class="rounded border border-line px-1 font-mono text-[10px] leading-4 text-ink-muted @max-[1028px]:hidden"
				>{{ tab.hint }}</kbd
			>
		</button>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import {
		type DecisionsTab,
		type DecisionsTabsState,
		selectDecisionsTab,
	} from '@/decisions/titlebarTabs';
	import { computed, defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'DockedDecisionsTabs',
		props: {
			state: {
				type: Object as PropType<DecisionsTabsState>,
				required: true,
			},
		},
		setup(props) {
			const tabs = computed(() => [
				{
					key: 'diff' as DecisionsTab,
					label: t('decisions.tabs.changes'),
					count: props.state.threads,
					hint: '',
				},
				{
					key: 'checks' as DecisionsTab,
					label: t('decisions.tabs.checks'),
					count: props.state.checks,
					hint: '',
				},
				{
					key: 'chat' as DecisionsTab,
					label: t('decisions.tabs.chat'),
					count: 0,
					hint: 'C',
				},
			]);
			const select = (tab: DecisionsTab) => {
				void selectDecisionsTab(tab).catch(() => undefined);
			};
			return { tabs, select };
		},
	});
</script>
