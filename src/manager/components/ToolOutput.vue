<template>
	<pre class="call-out"><span
			v-for="(l, i) in lines"
			:key="i"
			:class="['dl', `dl-${l.kind}`]"
		>{{ l.text }}</span><span v-if="call.result" class="dl-result">{{
			call.result
		}}</span></pre>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { diffLines, type DiffLine } from '../toolOutput';
	import type { ToolCall } from '../types';

	export default defineComponent({
		name: 'ManagerToolOutput',
		props: {
			call: { type: Object as PropType<ToolCall>, required: true },
		},
		computed: {
			lines(): DiffLine[] {
				return this.call.diff ? diffLines(this.call.diff) : [];
			},
		},
	});
</script>
