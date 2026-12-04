<template>
	<div class="pane">
		<div class="chat-wrap">
			<div ref="log" class="chat" @scroll="onScroll">
				<div v-if="messages.length === 0" class="placeholder">
					{{ $t('decisions.chat.empty') }}
				</div>
				<div
					v-for="message in messages"
					:key="message.seq"
					class="msg"
					:class="{
						me: message.author === 'owner',
						flash: highlightSeq === message.seq,
					}"
					:data-seq="message.seq"
				>
					<div class="who">
						<template v-if="message.author === 'owner'">{{
							$t('decisions.chat.you')
						}}</template>
						<template v-else><i></i>{{ $t('decisions.chat.agent') }}</template>
						<span
							v-if="message.created_ms"
							class="when"
							:title="fullLabel(message.created_ms)"
							>{{ timeLabel(message.created_ms) }}</span
						>
						<CopyButton v-if="isAgent(message)" :text="message.text" />
						<button
							v-if="canReply"
							type="button"
							class="reply-btn"
							data-act="reply"
							:aria-label="$t('decisions.chat.reply')"
							:title="$t('decisions.chat.reply')"
							@click="startReply(message)"
						>
							&#8617;
						</button>
					</div>
					<component
						:is="quoteOf(message) ? 'button' : 'div'"
						v-if="message.reply_to"
						class="quote"
						:class="{ gone: !quoteOf(message) }"
						:type="quoteOf(message) ? 'button' : undefined"
						@click="quoteOf(message) && jumpTo(message.reply_to)"
					>
						<template v-if="quoteOf(message)">
							<b>{{ authorLabel(quoteOf(message)!) }}</b>
							{{ snippet(quoteOf(message)!.text) }}
						</template>
						<template v-else>{{ $t('decisions.chat.quoteMissing') }}</template>
					</component>
					<div
						v-if="isAgent(message)"
						class="md"
						@click="onMarkdownClick"
						v-html="render(message.text)"
					></div>
					<template v-else>{{ message.text }}</template>
				</div>
				<div v-if="notice" class="msg typing">{{ notice }}</div>
			</div>
			<button
				v-if="!atBottom"
				type="button"
				class="jump"
				data-act="jump-bottom"
				:aria-label="$t('decisions.chat.jumpToLatest')"
				:title="$t('decisions.chat.jumpToLatest')"
				@click="jumpToBottom"
			>
				<span aria-hidden="true">&#8595;</span>
				<span v-if="unread > 0" class="jump-n">{{
					$t('decisions.chat.newCount', { n: unread })
				}}</span>
			</button>
		</div>
		<div class="chatbox">
			<div
				v-if="replyTo"
				class="reply-chip"
				data-chip="reply"
				@keydown.esc.stop.prevent="cancelReply"
			>
				<span class="reply-chip-text"
					>{{ $t('decisions.chat.replyingTo', { who: authorLabel(replyTo) }) }}
					<em>{{ snippet(replyTo.text) }}</em></span
				>
				<button
					type="button"
					class="reply-cancel"
					:aria-label="$t('decisions.chat.cancelReply')"
					:title="$t('decisions.chat.cancelReply')"
					@click="cancelReply"
				>
					&times;
				</button>
			</div>
			<textarea
				ref="input"
				v-model="text"
				rows="1"
				data-input="chat"
				:disabled="!canReply"
				:placeholder="
					canReply
						? $t('decisions.chat.placeholder')
						: $t('decisions.chat.unavailable')
				"
				@keydown="onKey"
			></textarea>
			<div v-if="!canReply" class="hint">
				{{ $t('decisions.chat.answerInSession') }}
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { autosizeTextarea } from '@/utils/commentComposer';
	import { defineComponent, type PropType } from 'vue';
	import { copyClick, renderWithCopy } from '../copy';
	import { agentWaitNotice } from '../diff';
	import { messageFullLabel, messageTimeLabel, replySnippet } from '../format';
	import { isSubmitKey } from '../keys';
	import { clickedHttpLink, isAgentMessage } from '../markdown';
	import {
		isAtBottom,
		loadStoredScroll,
		maxSeq,
		rememberScroll,
		restoreTarget,
		unreadCount,
	} from '../scroll';
	import type { CardMessage } from '../types';
	import CopyButton from './CopyButton.vue';

	export default defineComponent({
		name: 'ChatPane',
		components: { CopyButton },
		props: {
			messages: { type: Array as PropType<CardMessage[]>, required: true },
			canReply: { type: Boolean, required: true },
			final: { type: Boolean, required: true },
			listening: { type: Boolean, required: true },
			queued: { type: Boolean, default: false },
			typed: { type: Boolean, default: false },
			sessionGone: { type: Boolean, required: true },
			now: { type: Number, required: true },
			draft: { type: String, default: '' },
			cardId: { type: String, default: '' },
		},
		data() {
			return {
				atBottom: true,
				seenSeq: 0,
				unread: 0,
				replyTo: null as CardMessage | null,
				replySent: false,
				highlightSeq: null as number | null,
				highlightTimer: 0 as number,
				saveTimer: 0 as number,
			};
		},
		emits: ['send', 'open-link', 'update:draft'],
		computed: {
			text: {
				get(): string {
					return this.draft;
				},
				set(value: string) {
					this.$emit('update:draft', value);
				},
			},
			notice(): string | null {
				return agentWaitNotice(this.messages, {
					listening: this.listening,
					queued: this.queued,
					typed: this.typed,
					sessionGone: this.sessionGone,
					canReply: this.canReply,
					final: this.final,
					now: this.now,
				});
			},
		},
		mounted() {
			autosizeTextarea(this.$refs.input as HTMLTextAreaElement | undefined);
			this.restore();
			window.addEventListener('pagehide', this.saveNow);
		},
		beforeUnmount() {
			window.removeEventListener('pagehide', this.saveNow);
			window.clearTimeout(this.saveTimer);
			window.clearTimeout(this.highlightTimer);
			this.saveNow();
		},
		watch: {
			text(value: string) {
				if (value === '' && this.replySent) {
					this.replyTo = null;
					this.replySent = false;
				} else if (value !== '') {
					this.replySent = false;
				}
				void this.$nextTick(() =>
					autosizeTextarea(this.$refs.input as HTMLTextAreaElement | undefined),
				);
			},
			messages() {
				const stick = this.atBottom;
				void this.$nextTick(() => {
					const log = this.$refs.log as HTMLElement | undefined;
					if (!log) return;
					if (stick) {
						log.scrollTop = log.scrollHeight;
						this.seenSeq = maxSeq(this.messages);
						this.unread = 0;
					} else {
						this.unread = unreadCount(this.messages, this.seenSeq);
					}
				});
			},
		},
		methods: {
			timeLabel(ms: number): string {
				return messageTimeLabel(ms, this.now);
			},
			fullLabel: messageFullLabel,
			snippet: replySnippet,
			authorLabel(message: CardMessage): string {
				return message.author === 'owner'
					? this.$t('decisions.chat.you')
					: this.$t('decisions.chat.agent');
			},
			quoteOf(message: CardMessage): CardMessage | undefined {
				return message.reply_to === undefined
					? undefined
					: this.messages.find((m) => m.seq === message.reply_to);
			},
			startReply(message: CardMessage) {
				this.replyTo = message;
				this.replySent = false;
				this.focus();
			},
			cancelReply() {
				this.replyTo = null;
				this.replySent = false;
				this.focus();
			},
			restore() {
				const stored = this.cardId
					? loadStoredScroll()[this.cardId]
					: undefined;
				const seqs = this.messages.map((m) => m.seq);
				const target = restoreTarget(stored, seqs);
				void this.$nextTick(() => {
					const log = this.$refs.log as HTMLElement | undefined;
					if (!log) return;
					if (target.kind === 'bottom') {
						log.scrollTop = log.scrollHeight;
						this.atBottom = true;
						this.seenSeq = maxSeq(this.messages);
						return;
					}
					const el = this.messageEl(target.seq);
					if (el) {
						log.scrollTop +=
							el.getBoundingClientRect().top -
							log.getBoundingClientRect().top +
							target.offset;
					}
					this.atBottom = isAtBottom(
						log.scrollTop,
						log.clientHeight,
						log.scrollHeight,
					);
					this.seenSeq = this.atBottom
						? maxSeq(this.messages)
						: (stored?.last ?? 0);
					this.unread = this.atBottom
						? 0
						: unreadCount(this.messages, this.seenSeq);
				});
			},
			messageEl(seq: number): HTMLElement | null {
				const log = this.$refs.log as HTMLElement | undefined;
				return log?.querySelector<HTMLElement>(`[data-seq="${seq}"]`) ?? null;
			},
			onScroll() {
				const log = this.$refs.log as HTMLElement | undefined;
				if (!log) return;
				const at = isAtBottom(
					log.scrollTop,
					log.clientHeight,
					log.scrollHeight,
				);
				if (at) {
					this.seenSeq = maxSeq(this.messages);
					this.unread = 0;
				} else if (this.atBottom) {
					this.seenSeq = maxSeq(this.messages);
					this.unread = 0;
				}
				this.atBottom = at;
				if (!this.saveTimer) {
					this.saveTimer = window.setTimeout(() => {
						this.saveTimer = 0;
						this.saveNow();
					}, 250);
				}
			},
			saveNow() {
				const log = this.$refs.log as HTMLElement | undefined;
				if (!log || !this.cardId || this.messages.length === 0) return;
				const top = log.getBoundingClientRect().top;
				const anchor = this.atBottom
					? undefined
					: Array.from(log.querySelectorAll<HTMLElement>('[data-seq]')).find(
							(el) => el.getBoundingClientRect().bottom > top,
						);
				rememberScroll(this.cardId, {
					seq: anchor ? Number(anchor.dataset.seq) : null,
					offset: anchor ? top - anchor.getBoundingClientRect().top : 0,
					atBottom: this.atBottom,
					last: this.seenSeq,
					ts: Date.now(),
				});
			},
			jumpToBottom() {
				const log = this.$refs.log as HTMLElement | undefined;
				if (log) log.scrollTop = log.scrollHeight;
			},
			jumpTo(seq: number | undefined) {
				if (seq === undefined) return;
				const el = this.messageEl(seq);
				if (!el) return;
				el.scrollIntoView({ block: 'center', behavior: 'smooth' });
				this.highlightSeq = seq;
				window.clearTimeout(this.highlightTimer);
				this.highlightTimer = window.setTimeout(() => {
					this.highlightSeq = null;
				}, 1600);
			},
			isAgent: isAgentMessage,
			render: renderWithCopy,
			onMarkdownClick(event: MouseEvent) {
				if (copyClick(event)) return;
				const href = clickedHttpLink(event);
				if (href) this.$emit('open-link', href);
			},
			focus() {
				(this.$refs.input as HTMLTextAreaElement | undefined)?.focus();
			},
			onKey(event: KeyboardEvent) {
				if (event.key === 'Escape') {
					if (this.replyTo) {
						event.stopPropagation();
						this.cancelReply();
					}
					return;
				}
				if (isSubmitKey(event) && this.text.trim()) {
					event.preventDefault();
					this.replySent = this.replyTo !== null;
					this.atBottom = true;
					this.$emit('send', this.text.trim(), this.replyTo?.seq);
				}
			},
		},
	});
</script>
