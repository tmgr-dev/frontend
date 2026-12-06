<template>
	<div class="vs-seg" role="radiogroup" :aria-label="label">
		<button
			v-for="o in options"
			:key="o.value"
			type="button"
			role="radio"
			:class="['vs-seg-btn', { on: o.value === modelValue }]"
			:aria-checked="o.value === modelValue"
			:tabindex="o.value === modelValue ? 0 : -1"
			:disabled="disabled"
			@click="$emit('update:modelValue', o.value)"
			@keydown="onKey($event, o.value)"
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
		methods: {
			onKey(e: KeyboardEvent, value: string) {
				const step =
					e.key === 'ArrowRight' || e.key === 'ArrowDown'
						? 1
						: e.key === 'ArrowLeft' || e.key === 'ArrowUp'
							? -1
							: 0;
				if (!step) return;
				e.preventDefault();
				const i = this.options.findIndex((o) => o.value === value);
				const next =
					this.options[(i + step + this.options.length) % this.options.length];
				this.$emit('update:modelValue', next.value);
				const group = (e.currentTarget as HTMLElement).parentElement;
				void this.$nextTick(() =>
					(
						group?.querySelector('[aria-checked="true"]') as HTMLElement | null
					)?.focus(),
				);
			},
		},
	});
</script>
