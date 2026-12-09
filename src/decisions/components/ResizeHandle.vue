<template>
	<div
		class="resize-handle"
		:class="{ dragging }"
		role="separator"
		aria-orientation="vertical"
		tabindex="0"
		:aria-label="label"
		:aria-valuenow="value"
		:aria-valuemin="min"
		:aria-valuemax="max"
		@pointerdown="onDown"
		@pointermove="onMove"
		@pointerup="onUp"
		@pointercancel="onUp"
		@dblclick="$emit('reset')"
		@keydown="onKey"
	></div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { nextKeyWidth } from '../layout';

	export default defineComponent({
		name: 'ResizeHandle',
		props: {
			value: { type: Number, required: true },
			min: { type: Number, required: true },
			max: { type: Number, required: true },
			label: { type: String, required: true },
			invert: { type: Boolean, default: false },
		},
		emits: ['resize', 'reset'],
		data() {
			return { dragging: false, startX: 0, startValue: 0 };
		},
		methods: {
			onDown(event: PointerEvent) {
				if (event.button !== 0) return;
				this.dragging = true;
				this.startX = event.clientX;
				this.startValue = this.value;
				(event.target as HTMLElement).setPointerCapture?.(event.pointerId);
				event.preventDefault();
			},
			onMove(event: PointerEvent) {
				if (!this.dragging) return;
				const delta = event.clientX - this.startX;
				this.$emit('resize', this.startValue + (this.invert ? -delta : delta));
			},
			onUp(event: PointerEvent) {
				if (!this.dragging) return;
				this.dragging = false;
				(event.target as HTMLElement).releasePointerCapture?.(event.pointerId);
			},
			onKey(event: KeyboardEvent) {
				const next = nextKeyWidth(
					event.key,
					event.shiftKey,
					this.value,
					this.invert,
				);
				if (next === null) return;
				event.preventDefault();
				event.stopPropagation();
				this.$emit('resize', next);
			},
		},
	});
</script>
