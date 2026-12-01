<template>
	<div class="comp">
		<div class="cin">
			<slot name="popover"></slot>
			<div
				class="cbox"
				@dragover.prevent
				@drop.prevent="onDrop"
				@paste="onPaste"
			>
				<div v-if="hint" class="hintbar">
					<b class="mono">/{{ hint.name.replace(/^\//, '') }}</b>
					<span class="mono">{{ hint.args }}</span>
					<em>{{ hint.description }}</em>
				</div>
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
				<div v-if="attachments.length > 0" class="pend">
					<span
						v-for="(a, i) in attachments"
						:key="`${a.sha256 || a.name}-${i}`"
						:class="['pa', { 'pa-img': !!previews[a.sha256] }]"
					>
						<img
							v-if="previews[a.sha256]"
							:src="previews[a.sha256]"
							:alt="a.name"
							class="pa-thumb"
						/>
						<span v-else class="fi"><Icon name="file" /></span>
						<em>{{ a.name }}</em>
						<button
							type="button"
							:aria-label="
								$t('manager.composer.removeAttachment', { name: a.name })
							"
							@click="$emit('remove-attachment', i)"
						>
							<Icon name="x" />
						</button>
					</span>
				</div>
				<div class="in">
					<button
						type="button"
						class="clip"
						:aria-label="$t('manager.composer.attach')"
						:title="$t('manager.composer.attach')"
						@click="$emit('attach')"
					>
						<Icon name="clip" />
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
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { clipboardFiles } from '../clipboard';
	import type { SelectedQuote } from '../quoteSelection';
	import type { Attachment, ChatMessage, SlashCommand } from '../types';
	import Icon from './Icon.vue';
	import { authorLabel, truncate } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerComposer',
		components: { Icon },
		props: {
			modelValue: { type: String, default: '' },
			placeholder: { type: String, default: '' },
			replyTo: { type: Object as PropType<ChatMessage>, default: undefined },
			quotes: { type: Array as PropType<SelectedQuote[]>, default: () => [] },
			attachments: { type: Array as PropType<Attachment[]>, default: () => [] },
			previews: {
				type: Object as PropType<Record<string, string>>,
				default: () => ({}),
			},
			disabled: { type: Boolean, default: false },
			hint: { type: Object as PropType<SlashCommand>, default: undefined },
		},
		emits: [
			'update:modelValue',
			'send',
			'clear-reply',
			'remove-quote',
			'remove-attachment',
			'attach',
			'drop',
			'paste',
			'keydown',
		],
		watch: {
			modelValue(): void {
				void this.$nextTick(() => {
					const el = this.$refs.input as HTMLTextAreaElement | undefined;
					if (el) this.fit(el);
				});
			},
		},
		computed: {
			canSend(): boolean {
				return (
					!this.disabled &&
					(this.modelValue.trim() !== '' || this.attachments.length > 0)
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
			quoteWho(quote: SelectedQuote): string {
				return authorLabel(
					quote.source.author,
					(k) => this.$t(k),
					quote.source.user_turn,
					quote.source.room.kind,
				);
			},
			focus(): void {
				(this.$refs.input as HTMLTextAreaElement | undefined)?.focus();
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
				this.$emit('keydown', e);
				if (e.defaultPrevented) return;
				if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
					e.preventDefault();
					if (this.canSend) this.$emit('send');
				}
			},
			onDrop(e: DragEvent): void {
				const files = Array.from(e.dataTransfer?.files ?? []);
				if (files.length > 0) this.$emit('drop', files);
			},
			onPaste(e: ClipboardEvent): void {
				if (e.defaultPrevented) return;
				const files = clipboardFiles(e.clipboardData);
				if (files.length === 0) return;
				e.preventDefault();
				this.$emit('paste', files);
			},
		},
	});
</script>
