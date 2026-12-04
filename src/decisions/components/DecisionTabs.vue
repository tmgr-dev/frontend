<template>
	<div class="tabs" role="tablist">
		<button
			type="button"
			role="tab"
			:class="{ on: tab === 'diff' }"
			@click="$emit('select', 'diff')"
		>
			{{ $t('decisions.tabs.changes') }}
			<span v-if="threads" class="cnt">{{ threads }}</span>
		</button>
		<button
			type="button"
			role="tab"
			:class="{ on: tab === 'checks' }"
			@click="$emit('select', 'checks')"
		>
			{{ $t('decisions.tabs.checks') }}
			<span v-if="checks" class="cnt">{{ checks }}</span>
		</button>
		<button
			type="button"
			role="tab"
			:class="{ on: tab === 'chat' }"
			@click="$emit('select', 'chat')"
		>
			{{ $t('decisions.tabs.chat') }} <kbd v-if="showKbd">C</kbd>
		</button>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { DecisionsTab } from '../titlebarTabs';

	export default defineComponent({
		name: 'DecisionTabs',
		props: {
			tab: { type: String as PropType<DecisionsTab>, required: true },
			threads: { type: Number, default: 0 },
			checks: { type: Number, default: 0 },
			showKbd: { type: Boolean, default: true },
		},
		emits: ['select'],
	});
</script>
