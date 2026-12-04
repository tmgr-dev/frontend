<template>
	<div
		data-tauri-drag-region
		data-testid="docked-terminal-tabs"
		class="flex min-w-0 flex-1 items-center gap-1"
	>
		<div
			data-tauri-drag-region
			role="tablist"
			class="flex min-w-0 flex-1 [scrollbar-width:none] items-center gap-1 overflow-x-auto [&::-webkit-scrollbar]:hidden"
		>
			<div
				v-for="tab in state.tabs"
				:key="tab.id"
				:data-testid="`docked-terminal-tab-${tab.id}`"
				class="inline-flex shrink-0 items-center rounded-lg border border-line text-[12px] transition-colors hover:bg-sidebar-accent"
				:class="
					tab.id === state.activeId
						? 'bg-sidebar-accent text-ink'
						: 'text-ink-muted'
				"
			>
				<button
					type="button"
					role="tab"
					:data-testid="`docked-terminal-select-${tab.id}`"
					:aria-selected="tab.id === state.activeId ? 'true' : 'false'"
					class="inline-flex min-w-[72px] items-center gap-1.5 rounded-l-lg py-1 pr-1 pl-2.5 focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
					@click="send('select', tab.id)"
				>
					<span
						class="h-2 w-2 shrink-0 rounded-full"
						:class="DOT_CLASS[tab.dot]"
						:data-dot="tab.dot"
					/>
					<span class="max-w-[160px] truncate">{{ tab.title }}</span>
				</button>
				<button
					type="button"
					:data-testid="`docked-terminal-close-${tab.id}`"
					title="Close tab (shells keep running)"
					aria-label="Close tab (shells keep running)"
					class="rounded-r-lg px-1.5 py-1 text-ink-muted hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
					@click="send('close', tab.id)"
				>
					×
				</button>
			</div>
		</div>
		<button
			type="button"
			data-testid="docked-terminal-new"
			title="New terminal"
			aria-label="New terminal"
			class="shrink-0 rounded-lg border border-line px-2 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
			@click="send('new')"
		>
			+
		</button>
		<span
			v-if="state.voice !== 'idle'"
			data-testid="voice-state"
			class="shrink-0 text-[12px] text-ink-muted"
			>{{ state.voice === 'recording' ? 'Listening…' : 'Transcribing…' }}</span
		>
		<button
			type="button"
			data-testid="autocomplete-toggle"
			:aria-pressed="state.autocomplete ? 'true' : 'false'"
			:title="AUTOCOMPLETE_TITLE"
			:aria-label="AUTOCOMPLETE_TITLE"
			class="shrink-0 rounded-lg border border-line p-1.5 transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
			:class="
				state.autocomplete ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'
			"
			@click="send('autocomplete')"
		>
			<TextCursorInput class="h-3.5 w-3.5" aria-hidden="true" />
		</button>
		<button
			type="button"
			data-testid="polish-toggle"
			:aria-pressed="state.polish ? 'true' : 'false'"
			:disabled="!state.llmReady"
			:title="polishTitle"
			:aria-label="polishTitle"
			class="shrink-0 rounded-lg border border-line p-1.5 transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
			:class="state.polish ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'"
			@click="send('polish')"
		>
			<Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
		</button>
	</div>
</template>

<script lang="ts">
	import {
		sendTerminalHeaderAction,
		type TerminalDot,
		type TerminalHeaderAction,
		type TerminalHeaderState,
	} from '@/terminal/titlebarHeader';
	import { Sparkles, TextCursorInput } from 'lucide-vue-next';
	import { computed, defineComponent, type PropType } from 'vue';

	const DOT_CLASS: Record<TerminalDot, string> = {
		running: 'bg-blue-500 motion-safe:animate-pulse',
		waiting: 'bg-amber-500',
		done: 'bg-emerald-500',
		error: 'bg-red-500',
		exited: 'bg-slate-400',
	};
	const AUTOCOMPLETE_TITLE =
		'Show command suggestions while typing; press Right Arrow to accept';

	export default defineComponent({
		name: 'DockedTerminalTabs',
		components: { Sparkles, TextCursorInput },
		props: {
			state: {
				type: Object as PropType<TerminalHeaderState>,
				required: true,
			},
		},
		setup(props) {
			const polishTitle = computed(() =>
				props.state.llmReady
					? 'Polish dictated text with the voice LLM'
					: 'Set up an LLM in Manager settings to polish dictation',
			);
			const send = (action: TerminalHeaderAction, id?: string) => {
				void sendTerminalHeaderAction({ action, id }).catch(() => undefined);
			};
			return { send, polishTitle, DOT_CLASS, AUTOCOMPLETE_TITLE };
		},
	});
</script>
