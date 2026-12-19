<template>
	<div class="trust-overlay" @click.self="$emit('cancel')" @paste.stop>
		<div
			ref="dialog"
			class="trust-dialog wide pasted-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-pasted-title"
			@keydown="onKey"
		>
			<div class="pasted-dialog-head">
				<h2 id="mgr-pasted-title">
					{{ $t('manager.composer.editPastedTitle') }}
				</h2>
				<span class="pasted-dialog-meta">
					{{
						$t('manager.composer.pastedMeta', {
							words: wordCount,
							lines: lineCount,
						})
					}}
				</span>
			</div>
			<textarea
				v-model="draft"
				class="pasted-dialog-textarea"
				rows="12"
				data-autofocus
				:placeholder="$t('manager.composer.pastedPlaceholder')"
				:aria-label="$t('manager.composer.editPastedTitle')"
				@keydown="onTextareaKey"
			></textarea>
			<div class="trust-actions">
				<button type="button" class="btn" @click="$emit('cancel')">
					{{ $t('manager.composer.pastedCancel') }}
				</button>
				<button
					type="button"
					class="btn primary"
					:disabled="!canSave"
					@click="onSave"
				>
					{{ $t('manager.composer.pastedSave') }}
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { countLines, countWords, normalizePastedText } from '../smartPaste';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	export default defineComponent({
		name: 'ManagerPastedBlockDialog',
		props: {
			text: { type: String, required: true },
		},
		emits: ['save', 'cancel'],
		data() {
			return {
				draft: this.text,
				opener: null as HTMLElement | null,
			};
		},
		computed: {
			wordCount(): number {
				return countWords(this.draft);
			},
			lineCount(): number {
				return countLines(this.draft);
			},
			canSave(): boolean {
				return this.draft.trim().length > 0;
			},
		},
		watch: {
			text(next: string): void {
				this.draft = next;
			},
		},
		mounted() {
			this.opener = document.activeElement as HTMLElement | null;
			focusInitial(this.$refs.dialog as HTMLElement);
		},
		beforeUnmount() {
			if (this.opener?.isConnected) this.opener.focus();
		},
		methods: {
			onKey(e: KeyboardEvent): void {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.$emit('cancel'),
				);
			},
			onTextareaKey(e: KeyboardEvent): void {
				if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && this.canSave) {
					e.preventDefault();
					this.onSave();
				}
			},
			onSave(): void {
				if (!this.canSave) return;
				this.$emit('save', normalizePastedText(this.draft));
			},
		},
	});
</script>
