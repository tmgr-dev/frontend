<template>
	<div class="trust-overlay" @click.self="requestClose">
		<div
			ref="dialog"
			class="trust-dialog artifact-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-artifact-title"
			@keydown="onKey"
		>
			<ArtifactViewer
				:room="room"
				:artifact-name="initialName"
				:artifact-version="initialVersion"
				:initial-mode="initialMode"
				:initial-draft-name="initialDraftName"
				:initial-draft-content="initialDraftContent"
				:initial-draft-summary="initialDraftSummary"
				:create="create"
				:refresh-token="refreshToken"
				:pending-replies="pendingReplies"
				title-id="mgr-artifact-title"
				id-prefix="mgr-artifact-modal"
				@saved="$emit('saved', $event)"
				@quote="$emit('quote', $event)"
				@add-pending-reply="$emit('add-pending-reply', $event)"
				@send-immediate-reply="$emit('send-immediate-reply', $event)"
				@copy="$emit('copy', $event)"
				@cancel-create="requestClose"
				@busy-change="busy = $event"
			>
				<template #head-trailing>
					<button
						type="button"
						class="reader-close"
						data-autofocus
						:disabled="busy"
						:aria-label="$t('manager.messages.closeReader')"
						:title="$t('manager.messages.closeReader')"
						@click="requestClose"
					>
						<Icon name="x" />
					</button>
				</template>
			</ArtifactViewer>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { ArtifactMode } from '../artifacts';
	import type { PendingReply } from '../pendingReplies';
	import type { RoomRef } from '../types';
	import ArtifactViewer from './ArtifactViewer.vue';
	import Icon from './Icon.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	export default defineComponent({
		name: 'ManagerArtifactDialog',
		components: { ArtifactViewer, Icon },
		props: {
			room: { type: Object as PropType<RoomRef>, required: true },
			initialName: { type: String, default: '' },
			initialVersion: { type: Number, default: undefined },
			initialMode: {
				type: String as PropType<ArtifactMode>,
				default: 'view',
			},
			initialDraftName: { type: String, default: undefined },
			initialDraftContent: { type: String, default: undefined },
			initialDraftSummary: { type: String, default: undefined },
			create: { type: Boolean, default: false },
			refreshToken: { type: Number, default: 0 },
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
		},
		emits: [
			'close',
			'saved',
			'quote',
			'add-pending-reply',
			'send-immediate-reply',
			'copy',
		],
		data() {
			return {
				opener: null as HTMLElement | null,
				busy: false,
			};
		},
		mounted() {
			this.opener = document.activeElement as HTMLElement | null;
			focusInitial(this.$refs.dialog as HTMLElement);
			window.addEventListener('keydown', this.onWindowKey);
		},
		beforeUnmount() {
			window.removeEventListener('keydown', this.onWindowKey);
			if (this.opener?.isConnected) this.opener.focus();
		},
		methods: {
			requestClose() {
				if (this.busy) return;
				this.$emit('close');
			},
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.requestClose(),
				);
			},
			onWindowKey(e: KeyboardEvent) {
				if (e.key === 'Escape') {
					e.stopPropagation();
					this.requestClose();
				}
			},
		},
	});
</script>
