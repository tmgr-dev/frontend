<template>
	<div class="trust-overlay" @click.self="$emit('cancel')">
		<div
			ref="dialog"
			class="trust-dialog sta-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-send-agent-title"
			data-testid="send-to-agent-dialog"
			@keydown="onKey"
		>
			<h2 id="mgr-send-agent-title">
				{{ $t('manager.sendToAgent.title') }}
			</h2>
			<p class="sta-hint">{{ $t('manager.sendToAgent.hint') }}</p>
			<div v-if="excerpt" class="sta-preview">{{ excerpt }}</div>
			<div class="sta-list" role="listbox">
				<button
					v-for="room in rooms"
					:key="keyOf(room)"
					type="button"
					class="agrow sta-row"
					:data-testid="`send-agent-target-${keyOf(room)}`"
					@click="$emit('pick', keyOf(room))"
				>
					<Avatar
						:agent="room.room.kind === 'manager' ? undefined : room.agent"
						:manager="room.room.kind === 'manager'"
					/>
					<span class="am2">
						<b>{{ room.title }}</b>
						<small>{{ subtitleOf(room) }}</small>
					</span>
				</button>
			</div>
			<div class="trust-actions">
				<button
					type="button"
					class="btn"
					data-autofocus
					data-testid="send-to-agent-cancel"
					@click="$emit('cancel')"
				>
					{{ $t('manager.trust.cancel') }}
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { roomKey, type RoomInfo } from '../types';
	import Avatar from './Avatar.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';
	import { agentName } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerSendToAgentDialog',
		components: { Avatar },
		props: {
			rooms: { type: Array as PropType<RoomInfo[]>, required: true },
			excerpt: { type: String, default: '' },
		},
		emits: ['pick', 'cancel'],
		mounted() {
			focusInitial(this.$refs.dialog as HTMLElement);
		},
		methods: {
			keyOf(room: RoomInfo): string {
				return roomKey(room.room);
			},
			subtitleOf(room: RoomInfo): string {
				if (room.room.kind === 'manager') {
					return room.local
						? this.$t('manager.sendToAgent.localManager')
						: this.$t('manager.sendToAgent.manager');
				}
				return agentName(room.agent) || this.$t('manager.sendToAgent.session');
			},
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.$emit('cancel'),
				);
			},
		},
	});
</script>
