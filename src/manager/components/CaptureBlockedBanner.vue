<template>
	<div
		v-if="!hidden"
		class="mgr-banner cblock"
		role="region"
		:aria-label="$t('manager.captureBlocked.label')"
	>
		<div class="cblock-title">
			{{ $t('manager.captureBlocked.title', { name: agentName }) }}
		</div>
		<template v-if="local">
			<div v-if="confirming" class="cblock-confirm">
				<p>{{ $t('manager.captureBlocked.confirm', { name: agentName }) }}</p>
				<div class="cblock-actions">
					<button
						type="button"
						class="btn sm pri"
						:disabled="busy"
						@click="allow"
					>
						{{ $t('manager.captureBlocked.allow') }}
					</button>
					<button
						type="button"
						class="btn sm"
						:disabled="busy"
						@click="confirming = false"
					>
						{{ $t('manager.captureBlocked.cancel') }}
					</button>
				</div>
			</div>
			<div v-else class="cblock-actions">
				<button
					type="button"
					class="btn sm pri"
					:disabled="busy"
					@click="onAllow"
				>
					{{ $t('manager.captureBlocked.allow') }}
				</button>
				<button type="button" class="btn sm" @click="dismiss">
					{{ $t('manager.captureBlocked.notNow') }}
				</button>
			</div>
		</template>
		<div v-else>{{ remoteText }}</div>
		<div v-if="error" class="cblock-err" role="alert">{{ error }}</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, reactive, type PropType } from 'vue';
	import { managerAllowCapture } from '../api';
	import type { CaptureBlocked, RoomRef } from '../types';

	const dismissedRooms = reactive(new Set<string>());

	export default defineComponent({
		name: 'CaptureBlockedBanner',
		props: {
			room: { type: Object as PropType<RoomRef>, required: true },
			blocked: { type: Object as PropType<CaptureBlocked>, required: true },
			local: { type: Boolean, default: false },
		},
		data() {
			return { confirming: false, busy: false, error: '' };
		},
		computed: {
			roomKey(): string {
				return `${this.room.machine}/${this.room.session ?? ''}`;
			},
			hidden(): boolean {
				return dismissedRooms.has(this.roomKey);
			},
			agentName(): string {
				return this.$t(`manager.captureBlocked.agents.${this.blocked.agent}`);
			},
			remoteText(): string {
				const { agent, state } = this.blocked;
				if (agent === 'claude' || agent === 'codex') {
					return state === 'granted'
						? this.$t('manager.captureBlocked.remoteOpenDesktop')
						: this.$t('manager.captureBlocked.remoteAllow');
				}
				const command = `${agent}-allow`;
				return state === 'granted'
					? this.$t('manager.captureBlocked.remoteAgent', { command })
					: this.$t('manager.captureBlocked.remoteBoth', { command });
			},
		},
		methods: {
			onAllow() {
				if (this.blocked.state === 'granted') {
					void this.allow();
					return;
				}
				this.confirming = true;
			},
			dismiss() {
				dismissedRooms.add(this.roomKey);
			},
			async allow() {
				this.busy = true;
				this.error = '';
				try {
					await managerAllowCapture(this.room);
					this.confirming = false;
				} catch (e) {
					this.error = String(e);
				} finally {
					this.busy = false;
				}
			},
		},
	});
</script>

<style scoped>
	.cblock-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 6px;
	}
	.cblock-err {
		margin-top: 6px;
	}
</style>
