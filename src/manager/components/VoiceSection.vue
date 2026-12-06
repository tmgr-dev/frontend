<template>
	<section :class="['vs-sec', { open }]" :id="`vs-${id}`">
		<button
			type="button"
			class="vs-head"
			:aria-expanded="open"
			:aria-controls="`vs-body-${id}`"
			@click="$emit('toggle')"
		>
			<span class="vs-ico"><slot name="icon" /></span>
			<span class="vs-title">
				<b>{{ title }}</b>
				<span class="vs-status">
					<i v-if="tone" :class="['vs-dot', `vs-${tone}`]"></i>
					<em>{{ status }}</em>
				</span>
			</span>
			<span class="vs-chev" aria-hidden="true">&#9662;</span>
		</button>
		<div v-show="open" :id="`vs-body-${id}`" class="vs-body">
			<slot />
		</div>
	</section>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'VoiceSection',
		props: {
			id: { type: String, required: true },
			title: { type: String, required: true },
			status: { type: String, default: '' },
			tone: { type: String as PropType<string | null>, default: null },
			open: { type: Boolean, default: false },
		},
		emits: ['toggle'],
	});
</script>
