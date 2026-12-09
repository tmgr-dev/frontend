<template>
	<div class="flex flex-wrap gap-1.5" role="group" :aria-label="ariaLabel">
		<button
			v-for="c in LABEL_PALETTE"
			:key="c"
			type="button"
			:aria-label="c"
			:aria-pressed="modelValue === c"
			class="h-5 w-5 rounded-pill border-2 transition-transform hover:scale-110"
			:style="{
				background: c,
				borderColor: modelValue === c ? 'currentColor' : 'transparent',
			}"
			@click="emit('update:modelValue', c)"
		/>
	</div>
</template>

<script setup lang="ts">
	import { LABEL_PALETTE } from '@/utils/dailyRoutines/categoryMap';

	defineProps<{ modelValue: string; ariaLabel?: string }>();
	const emit = defineEmits<{ (e: 'update:modelValue', color: string): void }>();
</script>
