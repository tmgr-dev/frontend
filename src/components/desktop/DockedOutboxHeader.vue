<template>
	<div
		data-testid="docked-outbox-header"
		class="flex shrink-0 items-center gap-2"
	>
		<div
			data-tauri-drag-region
			class="flex items-center gap-2 rounded-full border border-line bg-sidebar-accent px-2.5 py-1 text-[12px]"
		>
			<div
				data-tauri-drag-region
				class="h-1.5 w-[84px] overflow-hidden rounded-full bg-line-strong @max-[900px]:hidden"
			>
				<div
					class="h-full rounded-full bg-emerald-500 transition-[width]"
					:style="{ width: `${percent}%` }"
				/>
			</div>
			<span
				data-testid="outbox-progress-text"
				data-tauri-drag-region
				class="font-semibold whitespace-nowrap text-ink-muted"
				:class="allClear ? 'text-emerald-600' : ''"
				>{{ text }}</span
			>
		</div>
		<button
			type="button"
			data-testid="outbox-focus-toggle"
			:aria-pressed="state.focus ? 'true' : 'false'"
			class="inline-flex items-center gap-1.5 rounded-lg border border-line-strong px-2.5 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
			:class="
				state.focus
					? 'bg-sidebar-accent text-ink'
					: 'bg-transparent text-ink-muted'
			"
			@click="toggleFocus"
		>
			{{ $t('outbox.window.focus') }}
			<kbd
				class="rounded border border-line px-1 font-mono text-[10px] leading-4 text-ink-muted @max-[900px]:hidden"
				>F</kbd
			>
		</button>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import {
		type OutboxHeaderState,
		sendOutboxHeaderAction,
	} from '@/outbox/titlebarHeader';
	import { computed, defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'DockedOutboxHeader',
		props: {
			state: {
				type: Object as PropType<OutboxHeaderState>,
				required: true,
			},
		},
		setup(props) {
			const allClear = computed(
				() => props.state.total > 0 && props.state.pending === 0,
			);
			const percent = computed(() =>
				props.state.total > 0
					? Math.min(
							100,
							Math.round((props.state.done / props.state.total) * 100),
						)
					: 0,
			);
			const text = computed(() =>
				allClear.value
					? t('outbox.window.allClear')
					: t('outbox.window.progress', {
							done: props.state.done,
							total: props.state.total,
						}),
			);
			const toggleFocus = () => {
				void sendOutboxHeaderAction('focus').catch(() => undefined);
			};
			return { allClear, percent, text, toggleFocus };
		},
	});
</script>
