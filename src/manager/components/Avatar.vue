<template>
	<span
		:class="[
			'av',
			size,
			`ag-${agentClass(agent)}`,
			{ mgr: manager, [`st-${state}`]: !!state },
		]"
		aria-hidden="true"
		>{{ avatarGlyph(agent, manager) }}<i v-if="showDot" class="av-dot"></i
	></span>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { agentClass, avatarGlyph } from './viewHelpers';

	const QUIET_STATES = ['idle', 'done'];

	export default defineComponent({
		name: 'ManagerAvatar',
		props: {
			agent: { type: String, default: undefined },
			manager: { type: Boolean, default: false },
			size: { type: String, default: '' },
			state: { type: String, default: undefined },
		},
		computed: {
			showDot(): boolean {
				return !!this.state && !QUIET_STATES.includes(this.state);
			},
		},
		methods: { agentClass, avatarGlyph },
	});
</script>
