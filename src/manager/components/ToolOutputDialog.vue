<template>
	<div class="trust-overlay" @click.self="$emit('close')" @click.stop>
		<div
			ref="dialog"
			class="trust-dialog reader-dialog tool-output-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-tool-output-title"
			@keydown="onKey"
		>
			<div class="reader-head">
				<div class="reader-meta">
					<h2 id="mgr-tool-output-title">{{ call.name }}</h2>
					<code v-if="call.summary" class="tool-output-sum">{{
						call.summary
					}}</code>
				</div>
				<div class="reader-actions">
					<button
						type="button"
						class="btn sm reader-copy"
						:aria-label="copyLabel"
						@click="onCopy"
					>
						<Icon :name="copied ? 'check' : 'copy'" />
						<span>{{ copyLabel }}</span>
					</button>
					<button
						type="button"
						class="reader-close"
						data-autofocus
						:aria-label="$t('manager.activity.closeOutput')"
						:title="$t('manager.activity.closeOutput')"
						@click="$emit('close')"
					>
						<Icon name="x" />
					</button>
				</div>
			</div>
			<div class="reader-body">
				<ToolOutput :call="call" />
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { copyText } from '../format';
	import { outputText } from '../toolOutput';
	import type { ToolCall } from '../types';
	import Icon from './Icon.vue';
	import ToolOutput from './ToolOutput.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	const COPIED_MS = 1500;

	export default defineComponent({
		name: 'ManagerToolOutputDialog',
		components: { Icon, ToolOutput },
		props: {
			call: { type: Object as PropType<ToolCall>, required: true },
		},
		emits: ['close'],
		data: () => ({
			opener: null as HTMLElement | null,
			copied: false,
			copyTimer: 0,
		}),
		computed: {
			copyLabel(): string {
				return this.copied
					? this.$t('manager.messages.copied')
					: this.$t('manager.messages.copy');
			},
		},
		mounted() {
			this.opener = document.activeElement as HTMLElement | null;
			focusInitial(this.$refs.dialog as HTMLElement);
			window.addEventListener('keydown', this.onWindowKey);
		},
		beforeUnmount() {
			window.removeEventListener('keydown', this.onWindowKey);
			window.clearTimeout(this.copyTimer);
			if (this.opener?.isConnected) this.opener.focus();
		},
		methods: {
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.$emit('close'),
				);
			},
			onWindowKey(e: KeyboardEvent) {
				if (e.key === 'Escape') {
					e.stopPropagation();
					this.$emit('close');
				}
			},
			onCopy() {
				void copyText(outputText(this.call)).then((ok) => {
					if (!ok) return;
					this.copied = true;
					window.clearTimeout(this.copyTimer);
					this.copyTimer = window.setTimeout(() => {
						this.copied = false;
					}, COPIED_MS);
				});
			},
		},
	});
</script>
