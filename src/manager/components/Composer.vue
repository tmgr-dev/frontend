<template>
	<div class="comp">
		<div class="cin">
			<slot name="popover"></slot>
			<div
				:class="[
					'cbox',
					voiceState ? `voice-${voiceState}` : '',
					{ 'is-drag-over': dragOver },
				]"
				:style="
					voiceState === 'listening'
						? { '--voice-level': String(voiceLevel) }
						: undefined
				"
				@dragenter="onDragEnter"
				@dragover="onDragOver"
				@dragleave="onDragLeave"
				@drop.prevent.stop="onDrop"
				@paste="onPaste"
			>
				<div v-if="hint" class="hintbar">
					<b class="mono">/{{ hint.name.replace(/^\//, '') }}</b>
					<span class="mono">{{ hint.args }}</span>
					<em>{{ hint.description }}</em>
				</div>
				<div v-if="pendingReplies.length > 0" class="reply-chips">
					<div v-for="chip in pendingReplies" :key="chip.id" class="reply-chip">
						<button
							type="button"
							class="reply-chip-main"
							:title="chip.comment || chip.preview"
							@click="openChipEdit(chip, $event)"
						>
							<span class="reply-chip-icon" aria-hidden="true"
								><Icon name="reply"
							/></span>
							<span
								v-if="chip.kind === 'artifact' && chip.artifactName"
								class="reply-chip-badge"
							>
								<Icon name="file" />
								<span>{{ chip.artifactName }}</span>
								<span v-if="chip.artifactVersion"
									>v{{ chip.artifactVersion }}</span
								>
							</span>
							<span class="reply-chip-text">{{
								chip.comment || chip.preview
							}}</span>
						</button>
						<button
							type="button"
							class="reply-chip-remove"
							:aria-label="$t('manager.inlineReply.delete')"
							@click.stop="onRemoveChip(chip.id)"
						>
							<Icon name="x" />
						</button>
					</div>
				</div>
				<InlineReplyPopover
					v-if="editingChip && editingRect"
					mode="edit"
					:anchor-rect="editingRect"
					:excerpt="editingChip.excerpt"
					:artifact-name="editingChip.artifactName"
					:artifact-version="editingChip.artifactVersion"
					:initial-comment="editingChip.comment"
					@save="onSaveChipEdit"
					@delete="onDeleteChipEdit"
					@close="closeChipEdit"
				/>
				<div v-if="quotes.length > 0" class="qlist">
					<div v-if="quotes.length > 1" class="qlist-head">
						<button type="button" class="qclear" @click="$emit('clear-reply')">
							{{ $t('manager.composer.clearQuotes') }}
						</button>
					</div>
					<div v-for="q in quotes" :key="q.id" class="rbar">
						<span class="rbi"><Icon name="reply" /></span>
						<div class="rq">
							<b>{{ $t('manager.composer.quoting', { who: quoteWho(q) }) }}</b>
							<span>{{ q.preview }}</span>
						</div>
						<button
							type="button"
							:aria-label="
								$t('manager.composer.removeQuote', { who: quoteWho(q) })
							"
							@click="$emit('remove-quote', q.id)"
						>
							<Icon name="x" />
						</button>
					</div>
				</div>
				<div v-else-if="replyTo" class="rbar">
					<span class="rbi"><Icon name="reply" /></span>
					<div class="rq">
						<b>{{ $t('manager.composer.replyingTo', { who: replyWho }) }}</b
						><span>{{ truncate(replyTo.body_md, 110) }}</span>
					</div>
					<button
						type="button"
						:aria-label="$t('manager.composer.cancelReply')"
						@click="$emit('clear-reply')"
					>
						<Icon name="x" />
					</button>
				</div>
				<div v-if="numberedPastedBlocks.length > 0" class="pasted-chips">
					<div
						v-for="item in numberedPastedBlocks"
						:key="item.block.id"
						class="pasted-chip"
					>
						<button
							type="button"
							class="pasted-chip-main"
							:title="truncate(item.block.text, 160)"
							@click="openPastedEdit(item.block.id)"
						>
							<span class="pasted-chip-icon" aria-hidden="true"
								><Icon name="file"
							/></span>
							<span class="pasted-chip-badge">{{
								$t('manager.composer.pastedBadge', { n: item.number })
							}}</span>
							<span class="pasted-chip-text"
								>·
								{{
									$t('manager.composer.pastedWords', {
										words: countWords(item.block.text),
									})
								}}</span
							>
						</button>
						<button
							type="button"
							class="pasted-chip-insert"
							:title="$t('manager.composer.insertRefHint', { ref: item.token })"
							:aria-label="
								$t('manager.composer.insertRefHint', { ref: item.token })
							"
							@click.stop="insertPastedRef(item)"
						>
							<Icon name="plus" />
						</button>
						<button
							type="button"
							class="pasted-chip-remove"
							:aria-label="$t('manager.composer.removePasted')"
							@click.stop="onRemovePasted(item.block.id)"
						>
							<Icon name="x" />
						</button>
					</div>
				</div>
				<div v-if="numberedAttachments.length > 0" class="pend">
					<div
						v-for="item in numberedAttachments"
						:key="`${item.attachment.sha256 || item.attachment.name}-${item.index}`"
						:class="['pa', item.kind === 'image' ? 'pa-img' : 'pa-file']"
					>
						<button
							v-if="previews[item.attachment.sha256]"
							type="button"
							class="pa-preview"
							:title="
								$t('manager.composer.previewAttachment', {
									name: item.attachment.name,
								})
							"
							:aria-label="
								$t('manager.composer.previewAttachment', {
									name: item.attachment.name,
								})
							"
							data-act="preview-attachment"
							@click.stop="openAttachmentPreview(item)"
						>
							<img
								:src="previews[item.attachment.sha256]"
								:alt="item.attachment.name"
								class="pa-thumb"
							/>
						</button>
						<button
							type="button"
							class="pa-main"
							:title="$t('manager.composer.insertRefHint', { ref: item.token })"
							:aria-label="
								$t('manager.composer.insertRefHint', { ref: item.token })
							"
							@click="insertAttachmentRef(item)"
						>
							<span
								v-if="!previews[item.attachment.sha256]"
								class="fi"
								aria-hidden="true"
								><Icon name="file"
							/></span>
							<span class="pa-badge">{{
								item.kind === 'image'
									? $t('manager.composer.imageBadge', { n: item.number })
									: $t('manager.composer.fileBadge', { n: item.number })
							}}</span>
							<em class="pa-name">{{ item.attachment.name }}</em>
							<span v-if="item.attachment.size > 0" class="pa-size">{{
								formatSize(item.attachment.size)
							}}</span>
						</button>
						<button
							type="button"
							class="pa-remove"
							:aria-label="
								$t('manager.composer.removeAttachment', {
									name: item.attachment.name,
								})
							"
							@click.stop="onRemoveAttachment(item.index)"
						>
							<Icon name="x" />
						</button>
					</div>
				</div>
				<div v-if="readOnly" class="in readonly-bar" role="status">
					<span class="readonly-icon" aria-hidden="true"
						><Icon name="lock"
					/></span>
					<span class="readonly-text">{{
						readOnlyReason || $t('manager.composer.readOnly')
					}}</span>
				</div>
				<div v-else class="in">
					<button
						v-if="allowAttachments"
						type="button"
						class="clip"
						:aria-label="$t('manager.composer.attach')"
						:title="$t('manager.composer.attach')"
						@click="$emit('attach')"
					>
						<Icon name="clip" />
					</button>
					<button
						v-if="allowAttachments"
						type="button"
						class="secret-btn"
						:aria-label="$t('manager.composer.sendSecret')"
						:title="$t('manager.composer.sendSecret')"
						:disabled="disabled"
						@click="openSecretBox"
					>
						<Icon name="lock" />
					</button>
					<textarea
						ref="input"
						rows="1"
						:value="modelValue"
						:placeholder="placeholder || $t('manager.composer.placeholder')"
						:aria-label="placeholder || $t('manager.composer.placeholder')"
						@input="onInput"
						@keydown="onKeydown"
					></textarea>
					<button
						type="button"
						class="go"
						:aria-label="$t('manager.composer.send')"
						:title="$t('manager.composer.send')"
						:disabled="!canSend"
						@click="$emit('send')"
					>
						<Icon name="send" />
					</button>
				</div>
			</div>
		</div>
		<PastedBlockDialog
			v-if="editingPastedBlock"
			:text="editingPastedBlock.text"
			@save="onSavePastedEdit"
			@cancel="closePastedEdit"
		/>
		<SecretBoxDialog
			v-if="secretBoxOpen"
			@created="onSecretCreated"
			@close="secretBoxOpen = false"
		/>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		extractDroppedFiles,
		hasDraggedFiles,
		insertReferenceAtCursor,
		numberAttachments,
		rewriteRefsOnAttachmentRemoval,
		type NumberedAttachment,
	} from '../attachmentChips';
	import { openImageLightbox } from '@/components/pages/editor/imageLightbox';
	import { clipboardFiles } from '../clipboard';
	import { applyMarkdownKeydown } from '../markdownInput';
	import type { PendingReply, SelectionRect } from '../pendingReplies';
	import type { SelectedQuote } from '../quoteSelection';
	import {
		countWords,
		numberPastedBlocks,
		rewriteRefsOnPastedRemoval,
		shouldCollapsePastedText,
		type NumberedPastedBlock,
		type PastedBlock,
	} from '../smartPaste';
	import type { Attachment, ChatMessage, SlashCommand } from '../types';
	import Icon from './Icon.vue';
	import InlineReplyPopover from './InlineReplyPopover.vue';
	import PastedBlockDialog from './PastedBlockDialog.vue';
	import SecretBoxDialog, {
		type SecretBoxCreatedPayload,
	} from './SecretBoxDialog.vue';
	import { authorLabel, formatSize, truncate } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerComposer',
		components: {
			Icon,
			InlineReplyPopover,
			PastedBlockDialog,
			SecretBoxDialog,
		},
		props: {
			modelValue: { type: String, default: '' },
			placeholder: { type: String, default: '' },
			replyTo: { type: Object as PropType<ChatMessage>, default: undefined },
			quotes: { type: Array as PropType<SelectedQuote[]>, default: () => [] },
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
			pastedBlocks: {
				type: Array as PropType<PastedBlock[]>,
				default: () => [],
			},
			attachments: { type: Array as PropType<Attachment[]>, default: () => [] },
			previews: {
				type: Object as PropType<Record<string, string>>,
				default: () => ({}),
			},
			disabled: { type: Boolean, default: false },
			readOnly: { type: Boolean, default: false },
			readOnlyReason: { type: String, default: '' },
			allowAttachments: { type: Boolean, default: true },
			voiceState: {
				type: String as PropType<'listening' | 'asleep' | ''>,
				default: '',
			},
			voiceLevel: { type: Number, default: 0 },
			hint: { type: Object as PropType<SlashCommand>, default: undefined },
		},
		emits: [
			'update:modelValue',
			'send',
			'clear-reply',
			'remove-quote',
			'update-pending-reply',
			'remove-pending-reply',
			'paste-block',
			'update-pasted-block',
			'remove-pasted-block',
			'remove-attachment',
			'attach',
			'drop',
			'drop-error',
			'paste',
			'keydown',
			'secret-created',
		],
		data() {
			return {
				editingChipId: '' as string,
				editingRect: null as SelectionRect | null,
				editingPastedId: '' as string,
				secretBoxOpen: false,
				dragDepth: 0,
				dragOver: false,
			};
		},
		watch: {
			modelValue(): void {
				void this.$nextTick(() => {
					const el = this.$refs.input as HTMLTextAreaElement | undefined;
					if (el) this.fit(el);
				});
			},
			pendingReplies(next: PendingReply[]): void {
				if (
					this.editingChipId &&
					!next.some((item) => item.id === this.editingChipId)
				) {
					this.closeChipEdit();
				}
			},
			pastedBlocks(next: PastedBlock[]): void {
				if (
					this.editingPastedId &&
					!next.some((item) => item.id === this.editingPastedId)
				) {
					this.closePastedEdit();
				}
			},
		},
		computed: {
			canSend(): boolean {
				return (
					!this.disabled &&
					(this.modelValue.trim() !== '' ||
						this.pastedBlocks.length > 0 ||
						this.attachments.length > 0 ||
						this.pendingReplies.length > 0)
				);
			},
			numberedAttachments(): NumberedAttachment[] {
				return numberAttachments(this.attachments);
			},
			numberedPastedBlocks(): NumberedPastedBlock[] {
				return numberPastedBlocks(this.pastedBlocks);
			},
			editingPastedBlock(): PastedBlock | null {
				if (!this.editingPastedId) return null;
				return (
					this.pastedBlocks.find((item) => item.id === this.editingPastedId) ??
					null
				);
			},
			editingChip(): PendingReply | null {
				if (!this.editingChipId) return null;
				return (
					this.pendingReplies.find((item) => item.id === this.editingChipId) ??
					null
				);
			},
			replyWho(): string {
				return this.replyTo
					? authorLabel(
							this.replyTo.author,
							(k) => this.$t(k),
							this.replyTo.user_turn,
							this.replyTo.room.kind,
						)
					: '';
			},
		},
		methods: {
			truncate,
			countWords,
			formatSize,
			openAttachmentPreview(item: NumberedAttachment): void {
				const images = this.numberedAttachments
					.filter(
						(entry) =>
							entry.kind === 'image' && this.previews[entry.attachment.sha256],
					)
					.map((entry) => ({
						key: entry.index,
						src: this.previews[entry.attachment.sha256],
						alt: entry.attachment.name,
						download: () => {
							const link = document.createElement('a');
							link.href = this.previews[entry.attachment.sha256];
							link.download = entry.attachment.name;
							link.click();
						},
					}));
				const start = images.findIndex((image) => image.key === item.index);
				if (start >= 0) openImageLightbox(images, start);
			},
			onRemoveAttachment(index: number): void {
				const rewritten = rewriteRefsOnAttachmentRemoval(
					this.modelValue,
					this.attachments,
					index,
				);
				if (rewritten !== this.modelValue) {
					this.$emit('update:modelValue', rewritten);
				}
				this.$emit('remove-attachment', index);
			},
			insertTokenAtCursor(token: string): void {
				if (this.readOnly) return;
				const el = this.$refs.input as HTMLTextAreaElement | undefined;
				const start =
					el && typeof el.selectionStart === 'number'
						? el.selectionStart
						: this.modelValue.length;
				const end =
					el && typeof el.selectionEnd === 'number' ? el.selectionEnd : start;
				const edit = insertReferenceAtCursor(
					this.modelValue,
					start,
					end,
					token,
				);
				if (el) {
					el.value = edit.value;
					el.focus();
					el.setSelectionRange(edit.cursor, edit.cursor);
					this.fit(el);
				}
				this.$emit('update:modelValue', edit.value);
				void this.$nextTick(() => {
					const input = this.$refs.input as HTMLTextAreaElement | undefined;
					if (!input || input.value !== edit.value) return;
					input.focus();
					input.setSelectionRange(edit.cursor, edit.cursor);
				});
			},
			insertAttachmentRef(item: NumberedAttachment): void {
				this.insertTokenAtCursor(item.token);
			},
			insertPastedRef(item: NumberedPastedBlock): void {
				this.insertTokenAtCursor(item.token);
			},
			openSecretBox(): void {
				if (this.readOnly || this.disabled) return;
				this.secretBoxOpen = true;
			},
			onSecretCreated(payload: SecretBoxCreatedPayload): void {
				this.secretBoxOpen = false;
				this.insertTokenAtCursor(payload.reference);
				this.$emit('secret-created', payload);
			},
			openPastedEdit(id: string): void {
				this.editingPastedId = id;
			},
			closePastedEdit(): void {
				this.editingPastedId = '';
			},
			onSavePastedEdit(text: string): void {
				if (!this.editingPastedId) return;
				this.$emit('update-pasted-block', {
					id: this.editingPastedId,
					text,
				});
				this.closePastedEdit();
			},
			onRemovePasted(id: string): void {
				if (this.editingPastedId === id) this.closePastedEdit();
				const idx = this.pastedBlocks.findIndex((b) => b.id === id);
				if (idx >= 0) {
					const rewritten = rewriteRefsOnPastedRemoval(
						this.modelValue,
						this.pastedBlocks,
						idx,
					);
					if (rewritten !== this.modelValue) {
						this.$emit('update:modelValue', rewritten);
					}
				}
				this.$emit('remove-pasted-block', id);
			},
			quoteWho(quote: SelectedQuote): string {
				return authorLabel(
					quote.source.author,
					(k) => this.$t(k),
					quote.source.user_turn,
					quote.source.room.kind,
				);
			},
			openChipEdit(chip: PendingReply, e: MouseEvent): void {
				if (this.editingChipId === chip.id) {
					this.closeChipEdit();
					return;
				}
				const target = e.currentTarget as HTMLElement | null;
				const rect = target?.getBoundingClientRect();
				if (!rect) return;
				this.editingChipId = chip.id;
				this.editingRect = {
					top: rect.top,
					left: rect.left,
					bottom: rect.bottom,
					right: rect.right,
					width: rect.width,
					height: rect.height,
				};
			},
			closeChipEdit(): void {
				this.editingChipId = '';
				this.editingRect = null;
			},
			onSaveChipEdit(comment: string): void {
				if (!this.editingChipId) return;
				this.$emit('update-pending-reply', {
					id: this.editingChipId,
					comment,
				});
				this.closeChipEdit();
			},
			onDeleteChipEdit(): void {
				if (!this.editingChipId) return;
				const id = this.editingChipId;
				this.closeChipEdit();
				this.$emit('remove-pending-reply', id);
			},
			onRemoveChip(id: string): void {
				if (this.editingChipId === id) this.closeChipEdit();
				this.$emit('remove-pending-reply', id);
			},
			focus(options?: FocusOptions): void {
				this.inputElement()?.focus(options);
			},
			inputElement(): HTMLTextAreaElement | null {
				if (this.readOnly || this.disabled) return null;
				return (this.$refs.input as HTMLTextAreaElement | undefined) ?? null;
			},
			onInput(e: Event): void {
				const el = e.target as HTMLTextAreaElement;
				this.fit(el);
				this.$emit('update:modelValue', el.value);
			},
			fit(el: HTMLTextAreaElement): void {
				if (el.value === '') {
					el.style.height = '';
					return;
				}
				el.style.height = 'auto';
				el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
			},
			onKeydown(e: KeyboardEvent): void {
				if (e.isComposing || e.keyCode === 229) return;
				this.$emit('keydown', e);
				if (e.defaultPrevented) return;
				if (e.key === 'Enter' && !e.shiftKey) {
					e.preventDefault();
					if (this.canSend) this.$emit('send');
					return;
				}
				const el = e.target as HTMLTextAreaElement | null;
				if (!el || typeof el.selectionStart !== 'number') return;
				const edit = applyMarkdownKeydown(
					el.value,
					el.selectionStart,
					el.selectionEnd ?? el.selectionStart,
					e,
				);
				if (!edit) return;
				e.preventDefault();
				el.value = edit.value;
				el.setSelectionRange(edit.selectionStart, edit.selectionEnd);
				this.fit(el);
				this.$emit('update:modelValue', edit.value);
				void this.$nextTick(() => {
					const input = this.$refs.input as HTMLTextAreaElement | undefined;
					if (!input || input.value !== edit.value) return;
					input.setSelectionRange(edit.selectionStart, edit.selectionEnd);
				});
			},
			onDragEnter(e: DragEvent): void {
				if (this.readOnly || !this.allowAttachments) return;
				if (!hasDraggedFiles(e.dataTransfer)) return;
				e.preventDefault();
				this.dragDepth += 1;
				this.dragOver = true;
			},
			onDragOver(e: DragEvent): void {
				if (this.readOnly || !this.allowAttachments) return;
				if (!hasDraggedFiles(e.dataTransfer)) return;
				e.preventDefault();
				if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
				this.dragOver = true;
			},
			onDragLeave(e: DragEvent): void {
				if (!this.dragOver && this.dragDepth <= 0) return;
				if (!hasDraggedFiles(e.dataTransfer) && this.dragDepth <= 0) return;
				this.dragDepth = Math.max(0, this.dragDepth - 1);
				if (this.dragDepth === 0) this.dragOver = false;
			},
			onDrop(e: DragEvent): void {
				this.dragDepth = 0;
				this.dragOver = false;
				if (this.readOnly || !this.allowAttachments) return;
				const { files, skippedDirectories } = extractDroppedFiles(
					e.dataTransfer,
				);
				if (files.length > 0) {
					this.$emit('drop', files, skippedDirectories);
					return;
				}
				if (skippedDirectories > 0) {
					this.$emit(
						'drop-error',
						this.$t('manager.composer.folderNotSupported'),
					);
				}
			},
			onPaste(e: ClipboardEvent): void {
				if (e.defaultPrevented) return;
				const files = clipboardFiles(e.clipboardData);
				if (files.length > 0) {
					e.preventDefault();
					this.$emit('paste', files);
					return;
				}
				if (e.target !== this.$refs.input) return;
				const text = e.clipboardData?.getData('text/plain') ?? '';
				if (!shouldCollapsePastedText(text)) return;
				e.preventDefault();
				this.$emit('paste-block', text);
			},
		},
	});
</script>
