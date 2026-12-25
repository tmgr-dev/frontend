<template>
	<div
		v-if="mode === 'pill'"
		ref="pill"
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
		<template v-if="quickReplies.length > 0">
			<span class="reply-pill-sep" aria-hidden="true"></span>
			<button
				v-for="chip in quickReplies"
				:key="chip"
				type="button"
				class="reply-quick-chip"
				:title="chip"
				@click="onQuickReply(chip)"
			>
				{{ chip }}
			</button>
		</template>
		<button
			ref="manageBtn"
			type="button"
			class="reply-pill-manage-btn"
			:aria-label="$t('manager.inlineReply.manageQuickReplies')"
			:title="$t('manager.inlineReply.manageQuickReplies')"
			@click="$emit('open-manage')"
		>
			<Icon name="plus" />
		</button>
	</div>

	<div
		v-else-if="mode === 'manage'"
		ref="popover"
		class="reply-inline-popover reply-quick-manage"
		:style="popoverStyle"
		role="dialog"
		:aria-label="$t('manager.inlineReply.quickRepliesTitle')"
		@mousedown.stop
		@keydown.esc.stop.prevent="$emit('close-manage')"
	>
		<div class="reply-quick-manage-head">
			<span class="reply-quick-manage-title">{{
				$t('manager.inlineReply.quickRepliesTitle')
			}}</span>
			<span class="reply-quick-manage-count"
				>{{ quickReplies.length }}/{{ maxQuickReplies }}</span
			>
			<button
				ref="manageDoneBtn"
				type="button"
				class="reply-popover-btn"
				:aria-label="$t('manager.inlineReply.quickRepliesDone')"
				:title="$t('manager.inlineReply.quickRepliesDone')"
				@click="$emit('close-manage')"
			>
				<Icon name="x" />
			</button>
		</div>

		<ul v-if="quickReplies.length > 0" class="reply-quick-list">
			<li
				v-for="(chip, idx) in quickReplies"
				:key="chip"
				class="reply-quick-item"
			>
				<span class="reply-quick-item-text" :title="chip">{{ chip }}</span>
				<div class="reply-quick-item-actions">
					<button
						v-if="quickReplies.length > 1"
						type="button"
						class="reply-quick-icon-btn"
						:disabled="idx === 0"
						:aria-label="$t('manager.inlineReply.moveUp')"
						:title="$t('manager.inlineReply.moveUp')"
						@click="$emit('move-quick-reply', { from: idx, to: idx - 1 })"
					>
						<Icon name="chevronUp" />
					</button>
					<button
						v-if="quickReplies.length > 1"
						type="button"
						class="reply-quick-icon-btn"
						:disabled="idx === quickReplies.length - 1"
						:aria-label="$t('manager.inlineReply.moveDown')"
						:title="$t('manager.inlineReply.moveDown')"
						@click="$emit('move-quick-reply', { from: idx, to: idx + 1 })"
					>
						<Icon name="chevronDown" />
					</button>
					<button
						type="button"
						class="reply-quick-icon-btn danger"
						:aria-label="$t('manager.inlineReply.removeQuickReply')"
						:title="$t('manager.inlineReply.removeQuickReply')"
						@click="onRemoveQuickReply(idx)"
					>
						<Icon name="trash" />
					</button>
				</div>
			</li>
		</ul>
		<p v-else class="reply-quick-empty">
			{{ $t('manager.inlineReply.quickRepliesEmpty') }}
		</p>

		<div v-if="quickReplies.length < maxQuickReplies" class="reply-popover-row">
			<input
				ref="manageInput"
				v-model="newQuickReply"
				type="text"
				class="reply-popover-input"
				:maxlength="maxQuickReplyLength"
				:placeholder="$t('manager.inlineReply.quickReplyPlaceholder')"
				:aria-label="$t('manager.inlineReply.quickReplyPlaceholder')"
				@input="quickReplyError = ''"
				@keydown="onManageInputKeydown"
			/>
			<button
				type="button"
				class="reply-popover-btn primary"
				:disabled="!newQuickReply.trim()"
				:aria-label="$t('manager.inlineReply.addQuickReply')"
				:title="$t('manager.inlineReply.addQuickReply')"
				@click="onSubmitQuickReply"
			>
				<Icon name="plus" />
			</button>
		</div>
		<p v-else class="reply-quick-limit">
			{{
				$t('manager.inlineReply.quickReplyLimitReached', {
					max: maxQuickReplies,
				})
			}}
		</p>
		<p v-if="quickReplyError" class="reply-quick-error" role="alert">
			{{ quickReplyError }}
		</p>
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
	import {
		MAX_QUICK_REPLIES,
		MAX_QUICK_REPLY_LENGTH,
		normalizeQuickReplyText,
	} from '../quickReplies';
	import Icon from './Icon.vue';

	export type InlineReplyMode = 'pill' | 'compose' | 'edit' | 'manage';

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
			quickReplies: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
		},
		emits: [
			'open-compose',
			'open-manage',
			'close-manage',
			'add',
			'send',
			'save',
			'delete',
			'close',
			'add-quick-reply',
			'remove-quick-reply',
			'move-quick-reply',
		],
		data() {
			return {
				draft: this.initialComment,
				newQuickReply: '',
				quickReplyError: '',
				maxQuickReplies: MAX_QUICK_REPLIES,
				maxQuickReplyLength: MAX_QUICK_REPLY_LENGTH,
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
				const chipsWidth = this.quickReplies.reduce(
					(acc, chip) => acc + Math.min(140, chip.length * 8 + 22) + 4,
					this.quickReplies.length > 0 ? 12 : 0,
				);
				const estimatedWidth = Math.min(vw - 24, 124 + chipsWidth);
				const center = this.anchorRect.left + this.anchorRect.width / 2;
				const left = Math.max(
					12,
					Math.min(vw - estimatedWidth - 12, center - estimatedWidth / 2),
				);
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
			mode(next: InlineReplyMode, prev: InlineReplyMode) {
				if (next === 'compose' || next === 'edit') {
					this.draft = this.initialComment;
					this.focusInput();
				} else if (next === 'manage') {
					this.newQuickReply = '';
					this.quickReplyError = '';
					this.focusManageControl();
				} else if (next === 'pill' && prev === 'manage') {
					void this.$nextTick(() => {
						const btn = this.$refs.manageBtn as HTMLButtonElement | undefined;
						btn?.focus();
					});
				}
			},
			initialComment(next: string) {
				this.draft = next;
			},
		},
		mounted() {
			if (this.mode === 'compose' || this.mode === 'edit') {
				this.focusInput();
			} else if (this.mode === 'manage') {
				this.focusManageControl();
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
			focusManageControl() {
				void this.$nextTick(() => {
					const input = this.$refs.manageInput as HTMLInputElement | undefined;
					if (input) {
						input.focus();
						return;
					}
					const done = this.$refs.manageDoneBtn as
						HTMLButtonElement | undefined;
					done?.focus();
				});
			},
			onRemoveQuickReply(idx: number) {
				this.$emit('remove-quick-reply', idx);
				this.focusManageControl();
			},
			fitInput() {
				const el = this.$refs.input as HTMLTextAreaElement | undefined;
				if (!el) return;
				el.style.height = 'auto';
				el.style.height = `${Math.min(el.scrollHeight, 100)}px`;
			},
			onQuickReply(chip: string) {
				if (this.busy) return;
				this.$emit('add', chip);
			},
			onSubmitQuickReply() {
				const cleaned = normalizeQuickReplyText(this.newQuickReply);
				if (!cleaned) return;
				if (this.quickReplies.length >= MAX_QUICK_REPLIES) {
					this.quickReplyError = String(
						this.$t('manager.inlineReply.quickReplyLimitReached', {
							max: MAX_QUICK_REPLIES,
						}),
					);
					return;
				}
				const key = cleaned.toLowerCase();
				if (this.quickReplies.some((item) => item.toLowerCase() === key)) {
					this.quickReplyError = String(
						this.$t('manager.inlineReply.quickReplyDuplicate'),
					);
					return;
				}
				this.quickReplyError = '';
				this.newQuickReply = '';
				this.$emit('add-quick-reply', cleaned);
				this.focusManageControl();
			},
			onManageInputKeydown(e: KeyboardEvent) {
				if (e.key === 'Escape') {
					e.preventDefault();
					e.stopPropagation();
					this.$emit('close-manage');
					return;
				}
				if (e.isComposing) return;
				if (e.key === 'Enter') {
					e.preventDefault();
					this.onSubmitQuickReply();
				}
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
				if (this.mode === 'pill') {
					const pill = this.$refs.pill as HTMLElement | undefined;
					const target = e.target instanceof Element ? e.target : null;
					if (
						pill &&
						e.target instanceof Node &&
						!pill.contains(e.target) &&
						!target?.closest('.selection-action, .txt')
					) {
						this.$emit('close');
					}
					return;
				}
				const root = this.$refs.popover as HTMLElement | undefined;
				if (root && e.target instanceof Node && !root.contains(e.target)) {
					this.$emit('close');
				}
			},
		},
	});
</script>
