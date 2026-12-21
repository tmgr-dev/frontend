<template>
	<div class="trust-overlay" @click.self="$emit('close')">
		<div
			ref="dialog"
			class="trust-dialog reader-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-reader-title"
			@keydown="onKey"
		>
			<div class="reader-head">
				<div class="reader-meta">
					<h2 id="mgr-reader-title">{{ authorTitle }}</h2>
					<time v-if="fullTime" class="reader-time" :datetime="isoTime">{{
						fullTime
					}}</time>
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
						:aria-label="$t('manager.messages.closeReader')"
						:title="$t('manager.messages.closeReader')"
						@click="$emit('close')"
					>
						<Icon name="x" />
					</button>
				</div>
			</div>
			<div class="reader-body">
				<MessageAttachments :items="message.attachments" :room="message.room" />
				<div
					v-if="html"
					class="txt"
					v-html="copyableHtml"
					@click="onBodyClick"
					@contextmenu="onBodyContextMenu"
				></div>
				<div v-else class="txt plain">{{ message.body_md }}</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		peekDecisionCardTitle,
		prefetchDecisionCardTitlesFromHtml,
		resolveDecisionCardPrefix,
	} from '../decisionCardTitles';
	import {
		addCopyButtons,
		addDecisionCardPills,
		addLinkCopyButtons,
		clickedDecisionCard,
		clickedExternalLink,
		copyBlockText,
		copyText,
		flashCopied,
		handleLinkCopyClick,
		toggleCodeBlockWrap,
	} from '../format';
	import {
		handleOpenInClick,
		handleOpenInContextMenu,
		openApps,
		type OpenInScope,
	} from '../openInApp';
	import { openChatLink } from '../openLink';
	import type { ChatMessage } from '../types';
	import Icon from './Icon.vue';
	import MessageAttachments from './MessageAttachments.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';
	import { authorLabel } from './viewHelpers';

	const COPIED_MS = 1500;

	export default defineComponent({
		name: 'ManagerMessageReaderDialog',
		components: { Icon, MessageAttachments },
		props: {
			message: { type: Object as PropType<ChatMessage>, required: true },
			html: { type: String, default: undefined },
			roomLocal: { type: Boolean, default: false },
		},
		emits: ['close', 'copy', 'open-decision'],
		data: () => ({
			opener: null as HTMLElement | null,
			copied: false,
			copyTimer: 0,
		}),
		watch: {
			html: {
				immediate: true,
				handler(value: string | undefined) {
					prefetchDecisionCardTitlesFromHtml(value);
				},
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
		computed: {
			authorTitle(): string {
				return authorLabel(
					this.message.author,
					(k) => this.$t(k),
					this.message.user_turn,
					this.message.room.kind,
				);
			},
			isoTime(): string {
				const d = new Date(this.message.ts_ms);
				return Number.isNaN(d.getTime()) ? '' : d.toISOString();
			},
			fullTime(): string {
				const d = new Date(this.message.ts_ms);
				if (Number.isNaN(d.getTime())) return '';
				return d.toLocaleString(undefined, {
					weekday: 'short',
					day: 'numeric',
					month: 'short',
					year: 'numeric',
					hour: '2-digit',
					minute: '2-digit',
					second: '2-digit',
				});
			},
			copyLabel(): string {
				return this.copied
					? this.$t('manager.messages.copied')
					: this.$t('manager.messages.copy');
			},
			openInScope(): OpenInScope {
				const supported = openApps.value?.supported === true;
				return { links: supported, paths: supported && this.roomLocal };
			},
			copyableHtml(): string | undefined {
				return this.html
					? addDecisionCardPills(
							addLinkCopyButtons(
								addCopyButtons(this.html, {
									copy: this.$t('manager.messages.copy'),
									copied: this.$t('manager.messages.copied'),
									wrap: this.$t('manager.messages.wrap'),
								}),
								{
									copy: this.$t('manager.messages.copyLink'),
									copied: this.$t('manager.messages.linkCopied'),
								},
								{
									...this.openInScope,
									label: this.$t('manager.openIn.trigger'),
								},
							),
							this.$t('manager.decision.openCard'),
							peekDecisionCardTitle,
							resolveDecisionCardPrefix,
						)
					: undefined;
			},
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
				this.$emit('copy', this.message.body_md);
				this.copied = true;
				window.clearTimeout(this.copyTimer);
				this.copyTimer = window.setTimeout(() => {
					this.copied = false;
				}, COPIED_MS);
			},
			onBodyContextMenu(e: MouseEvent) {
				handleOpenInContextMenu(e, this.openInScope);
			},
			onBodyClick(e: MouseEvent) {
				if (handleLinkCopyClick(e)) return;
				if (handleOpenInClick(e, this.openInScope)) return;
				const cardId = clickedDecisionCard(e);
				if (cardId) {
					const selection = window.getSelection();
					if (selection && !selection.isCollapsed) return;
					this.$emit('open-decision', cardId);
					return;
				}
				const target = e.target;
				if (!(target instanceof Element)) return;
				const wrapBtn = target.closest<HTMLElement>('.blk-wrap');
				if (wrapBtn) {
					toggleCodeBlockWrap(wrapBtn);
					return;
				}
				const btn = target.closest<HTMLElement>('.blk-copy');
				if (btn) {
					void copyText(copyBlockText(btn.closest('.blk'))).then((ok) => {
						if (ok) flashCopied(btn);
					});
					return;
				}
				const href = clickedExternalLink(e);
				if (href) {
					const selection = window.getSelection();
					if (selection && !selection.isCollapsed) return;
					openChatLink(e, href);
				}
			},
		},
	});
</script>
