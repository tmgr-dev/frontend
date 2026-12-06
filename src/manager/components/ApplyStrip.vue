<template>
	<div v-if="dirty || error" class="vs-apply-wrap">
		<div v-if="dirty" class="vs-apply" role="status">
			<span>{{ $t('manager.voice.unapplied') }}</span>
			<button
				type="button"
				class="btn sm vs-cancel"
				:disabled="saving"
				@click="$emit('cancel')"
			>
				{{ $t('manager.voice.cancel') }}
			</button>
			<button
				type="button"
				class="btn sm vs-apply-btn"
				:disabled="saving || blocked"
				:title="blocked ? blockedReason : ''"
				@click="$emit('apply')"
			>
				{{ $t(saving ? 'manager.voice.saving' : 'manager.voice.apply') }}
			</button>
		</div>
		<p v-if="dirty && blocked && blockedReason" class="vs-why">
			{{ blockedReason }}
		</p>
		<p v-if="error" class="vs-error" role="alert">{{ error }}</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';

	export default defineComponent({
		name: 'ApplyStrip',
		props: {
			dirty: { type: Boolean, default: false },
			saving: { type: Boolean, default: false },
			blocked: { type: Boolean, default: false },
			blockedReason: { type: String, default: '' },
			error: { type: String, default: '' },
		},
		emits: ['apply', 'cancel'],
	});
</script>
