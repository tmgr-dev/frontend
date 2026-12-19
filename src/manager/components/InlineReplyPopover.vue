<template>
	<div
		v-if="mode === 'pill'"
		class="reply-float-pill"
		:style="pillStyle"
		@mousedown.prevent
	>
		<button
			type="button"
			class="reply-pill-btn"
			:aria-label="$t('manager.inlineReply.replyPill')"
			:title="$t('manager.inlineReply.replyPill')"
			@click="$emit('open-compose')"
		>
			<span>{{ $t('manager.inlineReply.replyLabel') }}</span>
			<Icon name="reply" />
		</button>
	</div>

	<div
		v-else
		ref="popover"
		class="reply-inline-popover"
		:style="popoverStyle"
		role="dialog"
		:aria-label="
			mode === 'edit'
				? $t('manager.inlineReply.editTitle')
				: $t('manager.inlineReply.composeTitle')
		"
		@mousedown.stop
	>
		<div class="reply-popover-quote">
			<div v-if="artifactName" class="reply-popover-artifact-pill">
				<Icon name="file" />
				<span>{{ artifactName }}</span>
				<span v-if="artifactVersion">· v{{ artifactVersion }}</span>
			</div>
			<div class="reply-popover-excerpt">{{ excerpt }}</div>
		</div>
		<div class="reply-popover-row">
			<textarea
				ref="input"
				v-model="draft"
				rows="1"
				class="reply-popover-input"
				:placeholder="$t('manager.inlineReply.placeholder')"
				:aria-label="$t('manager.inlineReply.placeholder')"
				@input="fitInput"
				@keydown="onKeydown"
			></textarea>
			<div class="reply-popover-actions">
				<button
					v-if="mode === 'edit'"
					type="button"
					class="reply-popover-btn danger"
					:aria-label="$t('manager.inlineReply.delete')"
					:title="$t('manager.inlineReply.delete')"
					@click="$emit('delete')"
				>
					<Icon name="trash" />
				</button>
				<button
					type="button"
					class="reply-popover-btn"
					:disabled="busy"
					:aria-label="
						mode === 'edit'
							? $t('manager.inlineReply.save')
							: $t('manager.inlineReply.addToMessage')
					"
					:title="
						mode === 'edit'
							? $t('manager.inlineReply.save')
							: $t('manager.inlineReply.addToMessageHint')
					"
					@click="onAddOrSave"
				>
					<span class="reply-btn-glyph" aria-hidden="true"
						><Icon name="reply"
					/></span>
				</button>
				<button
					v-if="mode === 'compose'"
					type="button"
					class="reply-popover-btn primary"
					:disabled="busy"
					:aria-label="$t('manager.inlineReply.sendNow')"
					:title="$t('manager.inlineReply.sendNowHint')"
					@click="onSendNow"
				>
					<Icon name="reply" />
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { SelectionRect } from '../pendingReplies';
	import Icon from './Icon.vue';

	export type InlineReplyMode = 'pill' | 'compose' | 'edit';

	export default defineComponent({
		name: 'ManagerInlineReplyPopover',
		components: { Icon },
		props: {
			mode: {
				type: String as PropType<InlineReplyMode>,
				required: true,
			},
			anchorRect: {
				type: Object as PropType<SelectionRect>,
				required: true,
			},
			excerpt: { type: String, required: true },
			artifactName: { type: String, default: undefined },
			artifactVersion: { type: Number, default: undefined },
			initialComment: { type: String, default: '' },
			busy: { type: Boolean, default: false },
		},
		emits: ['open-compose', 'add', 'send', 'save', 'delete', 'close'],
		data() {
			return {
				draft: this.initialComment,
			};
		},
		computed: {
			pillStyle(): Record<string, string> {
				const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
				const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
				const gap = 10;
				const estimatedHeight = 32;
				const placeBelow = this.anchorRect.top < estimatedHeight + gap + 8;
				const top = placeBelow
					? Math.min(vh - estimatedHeight - 8, this.anchorRect.bottom + gap)
					: this.anchorRect.top - gap;
				const center = this.anchorRect.left + this.anchorRect.width / 2;
				const left = Math.max(12, Math.min(vw - 104, center - 44));
				return {
					top: `${Math.round(top)}px`,
					left: `${Math.round(left)}px`,
					...(placeBelow ? {} : { transform: 'translateY(-100%)' }),
				};
			},
			popoverStyle(): Record<string, string> {
				const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
				const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
				const width = Math.min(360, Math.max(240, vw - 24));
				const center = this.anchorRect.left + this.anchorRect.width / 2;
				const left = Math.max(
					12,
					Math.min(vw - width - 12, center - width / 2),
				);
				const preferAbove = this.anchorRect.top > 150;
				const top = preferAbove
					? Math.max(12, this.anchorRect.top - 128)
					: Math.min(vh - 140, this.anchorRect.bottom + 8);
				return {
					top: `${Math.round(top)}px`,
					left: `${Math.round(left)}px`,
					width: `${Math.round(width)}px`,
				};
			},
		},
		watch: {
			mode(next: InlineReplyMode) {
				if (next === 'compose' || next === 'edit') {
					this.draft = this.initialComment;
					this.focusInput();
				}
			},
			initialComment(next: string) {
				this.draft = next;
			},
		},
		mounted() {
			if (this.mode === 'compose' || this.mode === 'edit') {
				this.focusInput();
			}
			window.addEventListener('pointerdown', this.onOutsidePointer, true);
		},
		beforeUnmount() {
			window.removeEventListener('pointerdown', this.onOutsidePointer, true);
		},
		methods: {
			focusInput() {
				void this.$nextTick(() => {
					const el = this.$refs.input as HTMLTextAreaElement | undefined;
					if (el) {
						el.focus();
						this.fitInput();
					}
				});
			},
			fitInput() {
				const el = this.$refs.input as HTMLTextAreaElement | undefined;
				if (!el) return;
				el.style.height = 'auto';
				el.style.height = `${Math.min(el.scrollHeight, 100)}px`;
			},
			onAddOrSave() {
				if (this.busy) return;
				if (this.mode === 'edit') {
					this.$emit('save', this.draft.trim());
				} else {
					this.$emit('add', this.draft.trim());
				}
			},
			onSendNow() {
				if (this.busy) return;
				this.$emit('send', this.draft.trim());
			},
			onKeydown(e: KeyboardEvent) {
				if (e.key === 'Escape') {
					e.preventDefault();
					e.stopPropagation();
					this.$emit('close');
					return;
				}
				if (e.isComposing) return;
				if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
					e.preventDefault();
					if (this.mode === 'compose') {
						this.onSendNow();
					} else {
						this.onAddOrSave();
					}
					return;
				}
				if (e.key === 'Enter' && !e.shiftKey) {
					e.preventDefault();
					this.onAddOrSave();
				}
			},
			onOutsidePointer(e: PointerEvent) {
				if (this.mode === 'pill') return;
				const root = this.$refs.popover as HTMLElement | undefined;
				if (root && e.target instanceof Node && !root.contains(e.target)) {
					this.$emit('close');
				}
			},
		},
	});
</script>
