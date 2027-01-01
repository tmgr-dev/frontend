<template>
	<div
		class="recap-manul-sprite"
		:style="spriteStyle"
		role="img"
		aria-label="TMGR 16-bit Manul"
	/>
</template>

<script lang="ts">
	import { computed, defineComponent, onMounted, onUnmounted, ref } from 'vue';

	const COLS = 6;
	const ROWS = 5;
	const FRAME_COUNT = COLS * ROWS;
	const FRAME_MS = 80;

	export default defineComponent({
		name: 'RecapManulSprite',
		props: {
			height: {
				type: Number,
				default: 108,
			},
		},
		setup(props) {
			const frame = ref(0);
			let timer: ReturnType<typeof setInterval> | null = null;

			onMounted(() => {
				timer = setInterval(() => {
					frame.value = (frame.value + 1) % FRAME_COUNT;
				}, FRAME_MS);
			});

			onUnmounted(() => {
				if (timer) clearInterval(timer);
			});

			const spriteStyle = computed(() => {
				const h = props.height;
				const w = Math.round((h * 88) / 128);
				const col = frame.value % COLS;
				const row = Math.floor(frame.value / COLS);
				return {
					width: `${w}px`,
					height: `${h}px`,
					backgroundImage: 'url(/manul-idle-sheet.png)',
					backgroundRepeat: 'no-repeat',
					backgroundSize: `${w * COLS}px ${h * ROWS}px`,
					backgroundPosition: `${-col * w}px ${-row * h}px`,
				};
			});

			return { spriteStyle };
		},
	});
</script>

<style scoped>
	.recap-manul-sprite {
		image-rendering: pixelated;
		flex-shrink: 0;
	}
</style>
