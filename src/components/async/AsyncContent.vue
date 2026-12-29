<script setup lang="ts">
	import { Skeleton } from '@/components/ui/skeleton';
	import { useLoadingPresentation } from '@/composable/useLoadingPresentation';
	import { t } from '@/i18n';
	import { computed } from 'vue';
	const props = withDefaults(
		defineProps<{
			pending: boolean;
			loaded?: boolean;
			hasData?: boolean;
			error?: unknown;
			retry?: () => unknown;
			label?: string;
		}>(),
		{ loaded: false, hasData: false, label: '' },
	);
	const { available, busy, showSkeleton, showIndicator } =
		useLoadingPresentation({
			pending: () => props.pending,
			loaded: () => props.loaded,
			hasData: () => props.hasData,
			error: () => props.error,
		});
	const errorMessage = computed(() =>
		typeof props.error === 'string'
			? props.error
			: (props.error as { message?: string })?.message ||
				t('common.errors.generic'),
	);
</script>
<template>
	<div :aria-busy="busy" class="relative">
		<div
			v-if="showSkeleton"
			aria-hidden="true"
			:class="{ 'loading-static': !showIndicator }"
		>
			<slot name="skeleton"
				><div class="space-y-3 py-3">
					<Skeleton v-for="n in 4" :key="n" class="h-14 w-full" /></div
			></slot>
		</div>
		<slot v-if="available" />
		<p
			v-if="busy"
			role="status"
			:class="
				showIndicator && available
					? 'pointer-events-none absolute top-0 right-0 rounded bg-surface px-2 py-1 text-xs text-ink-subtle'
					: 'sr-only'
			"
		>
			{{
				available
					? $t('common.states.updating')
					: label || $t('common.states.loading')
			}}
		</p>
		<div
			v-if="error"
			role="alert"
			class="my-2 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/30 bg-destructive/5 p-3 text-sm text-ink dark:border-destructive/40 dark:bg-destructive/10"
		>
			<p>{{ errorMessage }}</p>
			<button
				v-if="retry"
				type="button"
				class="rounded-md border border-line bg-surface px-3 py-1.5 text-xs font-medium text-ink transition-colors hover:bg-surface-hover disabled:opacity-50"
				:disabled="pending"
				@click="retry"
			>
				{{ $t('common.actions.retry') }}
			</button>
		</div>
	</div>
</template>

<style scoped>
	.loading-static :deep(.animate-pulse) {
		animation: none;
	}
</style>
