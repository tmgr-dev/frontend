<template>
	<div
		data-testid="popped-out-placeholder"
		class="flex h-full min-h-0 flex-1 flex-col items-center justify-center gap-4 bg-background px-6 text-center"
	>
		<div
			class="flex h-12 w-12 items-center justify-center rounded-2xl border border-line bg-sidebar-accent text-ink-muted"
		>
			<component :is="icon" class="h-6 w-6" aria-hidden="true" />
		</div>
		<div class="flex max-w-sm flex-col gap-1">
			<h2 class="text-base font-semibold text-ink">{{ title }}</h2>
			<p class="text-sm text-ink-muted">
				{{ $t('desktop.rail.poppedPlaceholderHint') }}
			</p>
		</div>
		<div class="flex items-center gap-2">
			<button
				type="button"
				data-testid="popped-out-return"
				class="inline-flex items-center gap-1.5 rounded-lg bg-brand px-3.5 py-2 text-xs font-semibold text-white transition-opacity hover:opacity-90 focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
				:disabled="returning"
				@click="returnHere"
			>
				<Undo2 class="h-3.5 w-3.5" aria-hidden="true" />
				<span>{{ $t('desktop.rail.returnHere') }}</span>
			</button>
			<button
				type="button"
				data-testid="popped-out-focus"
				class="inline-flex items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-3.5 py-2 text-xs font-medium text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
				@click="focusWindow"
			>
				<ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
				<span>{{ $t('desktop.rail.focusWindow') }}</span>
			</button>
		</div>
	</div>
</template>

<script setup lang="ts">
	import { t } from '@/i18n';
	import {
		ClipboardCheck,
		ExternalLink,
		MessageSquare,
		Send,
		SquareTerminal,
		Undo2,
	} from 'lucide-vue-next';
	import { computed, ref } from 'vue';
	import type { DockedScreen } from './rail/railState';
	import { showScreen } from './rail/screenCommands';

	const props = defineProps<{
		screen: DockedScreen;
	}>();

	const returning = ref(false);
	const icon = computed(() => {
		switch (props.screen) {
			case 'decisions':
				return ClipboardCheck;
			case 'manager':
				return MessageSquare;
			case 'terminal':
				return SquareTerminal;
			default:
				return Send;
		}
	});
	const label = computed(() => t(`desktop.rail.${props.screen}`));
	const title = computed(() =>
		t('desktop.rail.poppedPlaceholderTitle', { screen: label.value }),
	);

	const returnHere = async () => {
		if (returning.value) return;
		returning.value = true;
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			await invoke('screen_dock_back', { screen: props.screen });
		} catch (error) {
			console.error(`Could not dock ${props.screen} back`, error);
		} finally {
			returning.value = false;
		}
	};

	const focusWindow = () => {
		void showScreen(props.screen);
	};
</script>
