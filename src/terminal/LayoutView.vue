<template>
	<div v-if="node.kind === 'split'" class="sp" :class="`sp-${node.dir}`">
		<LayoutView
			:node="node.a"
			:focus-id="focusId"
			:multi="multi"
			@focus="$emit('focus', $event)"
			@close="$emit('close', $event)"
			@ended="$emit('ended', $event)"
			@program="(id, records) => $emit('program', id, records)"
		/>
		<div class="gut"></div>
		<LayoutView
			:node="node.b"
			:focus-id="focusId"
			:multi="multi"
			@focus="$emit('focus', $event)"
			@close="$emit('close', $event)"
			@ended="$emit('ended', $event)"
			@program="(id, records) => $emit('program', id, records)"
		/>
	</div>
	<TerminalPane
		v-else
		:key="node.id"
		:leaf-id="node.id"
		:session-id="node.session"
		:machine="node.machine"
		:focused="node.id === focusId"
		:multi="multi"
		@focus="$emit('focus', $event)"
		@close="$emit('close', $event)"
		@ended="$emit('ended', $event)"
		@program="(id, records) => $emit('program', id, records)"
	/>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { LayoutNode } from './layout';
	import TerminalPane from './TerminalPane.vue';
	import type { ProgramRecord } from './types';

	export default defineComponent({
		name: 'LayoutView',
		components: { TerminalPane },
		props: {
			node: { type: Object as PropType<LayoutNode>, required: true },
			focusId: { type: String, required: true },
			multi: { type: Boolean, default: false },
		},
		emits: {
			focus: (_leafId: string) => true,
			close: (_leafId: string) => true,
			ended: (_sessionId: string) => true,
			program: (_sessionId: string, _records: ProgramRecord[]) => true,
		},
	});
</script>
