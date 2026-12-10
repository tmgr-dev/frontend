<template>
	<div
		class="mgr-banner rlimit-banner"
		role="status"
		:aria-label="$t('manager.rateLimit.label')"
	>
		<div class="rlimit-body">
			<div class="rlimit-title">{{ $t('manager.rateLimit.title') }}</div>
			<div class="rlimit-line">{{ limit.line }}</div>
		</div>
		<div v-if="canSwitch" class="rlimit-actions">
			<button
				type="button"
				class="btn sm pri"
				:disabled="busy"
				@click="$emit('switch')"
			>
				{{ $t('manager.header.switchAgent') }}
			</button>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { LimitHit } from '../types';

	export default defineComponent({
		name: 'RateLimitBanner',
		props: {
			limit: { type: Object as PropType<LimitHit>, required: true },
			canSwitch: { type: Boolean, default: false },
			busy: { type: Boolean, default: false },
		},
		emits: ['switch'],
	});
</script>
