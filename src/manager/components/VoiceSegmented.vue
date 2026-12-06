<template>
	<div class="vs-seg" role="radiogroup" :aria-label="label">
		<button
			v-for="o in options"
			:key="o.value"
			type="button"
			role="radio"
			:class="['vs-seg-btn', { on: o.value === modelValue }]"
			:aria-checked="o.value === modelValue"
			:disabled="disabled"
			@click="$emit('update:modelValue', o.value)"
		>
			{{ o.label }}
		</button>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'VoiceSegmented',
		props: {
			modelValue: { type: String, required: true },
			options: {
				type: Array as PropType<Array<{ value: string; label: string }>>,
				required: true,
			},
			label: { type: String, default: '' },
			disabled: { type: Boolean, default: false },
		},
		emits: ['update:modelValue'],
	});
</script>
