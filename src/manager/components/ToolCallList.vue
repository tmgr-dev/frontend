<template>
	<ul class="calls">
		<li
			v-for="(call, i) in calls"
			:key="call.n ?? i"
			:class="['call', { open: isOpen(call, i), err: call.error }]"
		>
			<button
				type="button"
				class="call-row"
				:aria-expanded="isOpen(call, i) ? 'true' : 'false'"
				:disabled="!expandable(call)"
				@click="toggle(call, i)"
			>
				<span class="call-name">{{ call.name }}</span>
				<code v-if="call.summary" class="call-sum">{{ call.summary }}</code>
				<span v-if="call.running" class="call-run" aria-hidden="true">…</span>
			</button>
			<div v-if="hasOutput(call)" class="call-box">
				<ToolOutput :call="call" />
				<button
					type="button"
					class="call-expand"
					:aria-label="$t('manager.activity.expandOutput')"
					:title="$t('manager.activity.expandOutput')"
					@click="viewing = keyOf(call, i)"
				>
					<Icon name="expand" />
				</button>
			</div>
			<ToolOutputDialog
				v-if="viewing === keyOf(call, i)"
				:call="call"
				@close="viewing = null"
			/>
		</li>
	</ul>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { hasOutput } from '../toolOutput';
	import type { ToolCall } from '../types';
	import Icon from './Icon.vue';
	import ToolOutput from './ToolOutput.vue';
	import ToolOutputDialog from './ToolOutputDialog.vue';

	export default defineComponent({
		name: 'ManagerToolCallList',
		components: { Icon, ToolOutput, ToolOutputDialog },
		props: {
			calls: { type: Array as PropType<ToolCall[]>, required: true },
		},
		data() {
			return {
				opened: {} as Record<string, boolean>,
				viewing: null as string | null,
			};
		},
		methods: {
			hasOutput,
			keyOf(call: ToolCall, i: number): string {
				return String(call.n ?? i);
			},
			expandable(call: ToolCall): boolean {
				return !!call.summary;
			},
			isOpen(call: ToolCall, i: number): boolean {
				return !!this.opened[this.keyOf(call, i)];
			},
			toggle(call: ToolCall, i: number) {
				if (!this.expandable(call)) return;
				const key = this.keyOf(call, i);
				this.opened = { ...this.opened, [key]: !this.opened[key] };
			},
		},
	});
</script>
