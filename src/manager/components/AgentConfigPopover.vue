<template>
	<div class="mh2-agent" @keydown.esc="close">
		<button
			ref="trigger"
			type="button"
			class="mh2-chip mh2-chip-btn"
			aria-haspopup="dialog"
			:aria-expanded="open ? 'true' : 'false'"
			:title="label"
			@click="open = !open"
		>
			<span class="mh2-chip-label">{{ label }}</span>
			<Icon name="chevronDown" />
		</button>
		<div v-if="open" class="mh2-pop" role="dialog" :aria-label="label">
			<div class="mh2-sec">
				<span class="mh2-sec-h">{{ $t('manager.panel.agent') }}</span>
				<div class="mh2-sec-row">
					<span>{{ agent }}</span>
					<button
						v-if="canSwitch"
						type="button"
						class="btn sm"
						:disabled="busy"
						@click="switchAgent"
					>
						{{ $t('manager.header.switchAgent') }}
					</button>
				</div>
			</div>
			<div v-if="canEffort" class="mh2-sec">
				<span class="mh2-sec-h">{{
					$t('manager.header.reasoningEffort')
				}}</span>
				<div
					class="effort-control"
					role="group"
					:aria-label="$t('manager.header.reasoningEffort')"
				>
					<button
						v-for="level in info.effort_options"
						:key="level"
						type="button"
						:class="{ on: level === info.effort }"
						:aria-pressed="level === info.effort ? 'true' : 'false'"
						:disabled="effortLocked"
						@click="pickEffort(level)"
					>
						{{ level }}
					</button>
				</div>
				<p v-if="effortLocked" class="mh2-note">
					{{ $t('manager.header.effortNote') }}
				</p>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { RoomInfo } from '../types';
	import Icon from './Icon.vue';
	import { agentName } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerAgentConfigPopover',
		components: { Icon },
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			label: { type: String, required: true },
			busy: { type: Boolean, default: false },
			effortBusy: { type: Boolean, default: false },
			canSwitch: { type: Boolean, default: false },
			canEffort: { type: Boolean, default: false },
		},
		emits: ['switch', 'effort'],
		data() {
			return { open: false };
		},
		computed: {
			agent(): string {
				return agentName(this.info.agent);
			},
			effortLocked(): boolean {
				return (
					this.busy ||
					this.effortBusy ||
					!['waiting', 'idle'].includes(this.info.state ?? '')
				);
			},
		},
		mounted() {
			document.addEventListener('pointerdown', this.onDocumentPointer);
			document.addEventListener('keydown', this.onDocumentKey);
		},
		beforeUnmount() {
			document.removeEventListener('pointerdown', this.onDocumentPointer);
			document.removeEventListener('keydown', this.onDocumentKey);
		},
		methods: {
			onDocumentKey(event: KeyboardEvent): void {
				if (this.open && event.key === 'Escape') this.close();
			},
			onDocumentPointer(event: Event): void {
				if (this.open && !this.$el.contains(event.target as Node))
					this.open = false;
			},
			close(): void {
				if (!this.open) return;
				this.open = false;
				(this.$refs.trigger as HTMLButtonElement | undefined)?.focus();
			},
			switchAgent(): void {
				this.open = false;
				this.$emit('switch');
			},
			pickEffort(target: string): void {
				if (
					!this.info.effort_options?.includes(target) ||
					target === this.info.effort
				)
					return;
				this.$emit('effort', {
					room: this.info.room,
					model: this.info.model,
					current: this.info.effort,
					target,
				});
			},
		},
	});
</script>
