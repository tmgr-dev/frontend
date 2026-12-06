<template>
	<label class="vs-switch-row">
		<span class="vs-switch-text">
			<b>{{ label }}</b>
			<small v-if="hint">{{ hint }}</small>
			<small v-if="disabledReason && disabled" class="vs-why">{{
				disabledReason
			}}</small>
		</span>
		<input
			type="checkbox"
			role="switch"
			class="vs-switch"
			:checked="modelValue"
			:disabled="disabled"
			@change="onChange"
		/>
	</label>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';

	export default defineComponent({
		name: 'VoiceSwitch',
		props: {
			modelValue: { type: Boolean, default: false },
			label: { type: String, required: true },
			hint: { type: String, default: '' },
			disabled: { type: Boolean, default: false },
			disabledReason: { type: String, default: '' },
		},
		emits: ['update:modelValue', 'change'],
		methods: {
			onChange(e: Event) {
				const input = e.target as HTMLInputElement;
				this.$emit('update:modelValue', input.checked);
				this.$emit('change', input.checked, input);
			},
		},
	});
</script>
