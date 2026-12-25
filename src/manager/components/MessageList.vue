<template>
	<div
		class="msgs"
		@pointerdown="onPointerDown"
		@pointerup="captureSelection"
		@keyup="captureSelection"
	>
		<div
			ref="scroll"
			class="scroll"
			role="log"
			tabindex="-1"
			:aria-label="$t('manager.messages.label')"
			@scroll.passive="onScroll"
			@wheel.passive="stopAutoScroll"
			@touchstart.passive="stopAutoScroll"
			@mousedown.passive="stopAutoScroll"
		>
			<div ref="inner" class="inner">
				<div v-if="messages.length === 0" class="empty">
					<Icon name="term" /><b>{{ $t('manager.messages.empty') }}</b
					><span>{{ emptyHint ?? $t('manager.messages.emptyHint') }}</span>
				</div>
				<template v-for="row in rows" :key="row.message.id">
					<div v-if="row.day" class="day">{{ row.day }}</div>
					<MessageBubble
						:message="row.message"
						:html="bodyHtml[row.message.id]"
						:reply-to="row.replyTo"
						:highlighted="highlightedMsgId === row.message.id"
						:grouped="row.grouped"
						:queued="queuedIds.includes(row.message.id)"
						:queued-why="queuedWhy[row.message.id]"
						:tools="toolsByMessage[row.message.id]"
						:calls="callsByMessage[row.message.id]"
						:delivery="deliveryById[row.message.id]"
						:delivery-who="deliveryWho"
						:delivery-machine="deliveryMachine"
						:room-local="roomLocal"
						:room-cwd="roomCwd"
						:manager-running="managerRunning"
						:manager-start-busy="managerStartBusy"
						:plugin-actions="pluginActions"
						:plugin-action-busy="pluginActionBusy"
						:selected-text="
							selected?.messageId === row.message.id &&
							selected?.roomKey === roomKey
								? selected.text
								: ''
						"
						@reply="$emit('reply', $event)"
						@jump-to-message="jumpToMessage"
						@copy="$emit('copy', $event)"
						@expand="$emit('expand', $event)"
						@to-outbox="$emit('to-outbox', $event)"
						@quote-selection="quoteSelected(row.message)"
						@copy-selection="copySelected(row.message)"
						@cancel-queued="$emit('cancel-queued', $event)"
						@retry="$emit('retry', $event)"
						@start-and-resend="$emit('start-and-resend', $event)"
						@copy-start-command="$emit('copy-start-command')"
						@open-artifact="$emit('open-artifact', $event)"
						@open-file="$emit('open-file', $event)"
						@open-decision="$emit('open-decision', $event)"
						@open-room="$emit('open-room', $event)"
						@draft-with-ai="$emit('draft-with-ai', $event)"
						@send-to-agent="$emit('send-to-agent', $event)"
						@create-task="$emit('create-task', $event)"
						@run-plugin-action="$emit('run-plugin-action', $event)"
					>
						<template #decision="slotProps">
							<slot name="decision" :message="slotProps.message"></slot>
						</template>
					</MessageBubble>
					<MentionReply
						v-if="mentionOf(row.message)"
						:message="row.message"
						:latest="mentionOf(row.message)!"
						:origin="origin"
						:supported="mentionSupported"
						:busy="!!mentionBusy[row.message.mention!.id]"
						:injected="!!mentionDone[row.message.mention!.id]"
						@open="$emit('open-room', $event)"
						@inject="$emit('inject', $event)"
					/>
				</template>
				<div v-if="working" class="live" role="status" aria-live="polite">
					<span class="live-dot" aria-hidden="true"></span>
					<span class="live-text">{{
						activity?.current ?? $t('manager.activity.working')
					}}</span>
				</div>
				<ToolCallList
					v-if="working && activity?.calls?.length"
					class="live-calls"
					:calls="liveCalls"
				/>
			</div>
		</div>
		<Transition name="date-pill-fade">
			<div
				v-if="floatingDateVisible && floatingDateLabel"
				class="floating-date-pill"
				aria-hidden="true"
			>
				{{ floatingDateLabel }}
			</div>
		</Transition>
		<Transition name="jump-fade">
			<button
				v-if="!pinned && (far || newBelow > 0)"
				type="button"
				class="jump"
				:aria-label="
					newBelow > 0
						? $t('manager.messages.scrollToLatestNew', newBelow)
						: $t('manager.messages.scrollToLatest')
				"
				:title="$t('manager.messages.scrollToLatest')"
				@click="jumpToEnd"
			>
				<Icon name="chevronDown" />
				<span v-if="newBelow > 0" class="jump-n" aria-hidden="true">{{
					newBelow
				}}</span>
			</button>
		</Transition>
		<InlineReplyPopover
			v-if="selected && selectionRect && replyPopoverMode"
			:mode="replyPopoverMode"
			:anchor-rect="selectionRect"
			:excerpt="selected.text"
			:quick-replies="quickReplies"
			@open-compose="replyPopoverMode = 'compose'"
			@open-manage="replyPopoverMode = 'manage'"
			@close-manage="replyPopoverMode = 'pill'"
			@add="onAddPendingReply"
			@send="onSendImmediateReply"
			@add-quick-reply="onAddQuickReply"
			@remove-quick-reply="onRemoveQuickReply"
			@move-quick-reply="onMoveQuickReply"
			@close="clearReplyPopover"
		/>
	</div>
</template>

<script lang="ts">
	import type { ManagerChatActionSnapshot } from '@/pluginSystem/host';
	import { defineComponent, type PropType } from 'vue';
	import type { Delivery } from '../delivery';
	import {
		FLOATING_DATE_HIDE_MS,
		findTopVisibleMessageTsInDom,
		formatFloatingDate,
	} from '../floatingDate';
	import { latestMentions, mentionRole } from '../mentions';
	import { buildRows, type MessageRow } from '../messageRows';
	import {
		AUTO_SCROLL_DEFAULT_PX,
		nextAutoScrollSpeed,
		planMessageScroll,
	} from '../messageScroll';
	import {
		findReplyHighlightRanges,
		rangeTextOffsets,
		REPLY_HIGHLIGHT_NAME,
		syncCustomHighlight,
		type NewPendingReply,
		type PendingReply,
		type SelectionRect,
	} from '../pendingReplies';
	import { quickRepliesStore } from '../quickReplies';
	import {
		readMessageSelection,
		type MessageSelection,
	} from '../quoteSelection';
	import {
		anchoredScrollTop,
		arrivalsAfter,
		isFarFromBottom,
		isNearBottom,
		newBelowCount,
		shouldLoadOlder,
	} from '../scrollLogic';
	import type {
		ActivityView,
		ChatMessage,
		MentionRef,
		RoomInfo,
		ToolCall,
	} from '../types';
	import Icon from './Icon.vue';
	import InlineReplyPopover, {
		type InlineReplyMode,
	} from './InlineReplyPopover.vue';
	import MentionReply from './MentionReply.vue';
	import MessageBubble from './MessageBubble.vue';
	import ToolCallList from './ToolCallList.vue';
	import { isOwnerMessage } from './viewHelpers';

	const isOwn = isOwnerMessage;

	const LIVE_CALLS = 5;
	const REPLY_JUMP_HIGHLIGHT_MS = 1600;

	export default defineComponent({
		name: 'ManagerMessageList',
		components: {
			Icon,
			InlineReplyPopover,
			MentionReply,
			MessageBubble,
			ToolCallList,
		},
		props: {
			messages: { type: Array as PropType<ChatMessage[]>, required: true },
			bodyHtml: {
				type: Object as PropType<Record<string, string>>,
				default: () => ({}),
			},
			now: { type: Number, default: () => Date.now() },
			roomLocal: { type: Boolean, default: false },
			roomCwd: { type: String, default: undefined },
			emptyHint: { type: String, default: undefined },
			queuedIds: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			queuedWhy: {
				type: Object as PropType<Record<string, string>>,
				default: () => ({}),
			},
			toolsByMessage: {
				type: Object as PropType<Record<string, string[]>>,
				default: () => ({}),
			},
			callsByMessage: {
				type: Object as PropType<Record<string, ToolCall[]>>,
				default: () => ({}),
			},
			deliveryById: {
				type: Object as PropType<Record<string, Delivery>>,
				default: () => ({}),
			},
			deliveryWho: { type: String, default: '' },
			deliveryMachine: { type: String, default: '' },
			managerRunning: { type: Boolean, default: false },
			managerStartBusy: { type: Boolean, default: false },
			activity: {
				type: Object as PropType<ActivityView | null>,
				default: null,
			},
			roomKey: { type: String, default: '' },
			handoffPredecessorKeys: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			shownRooms: {
				type: Object as PropType<Set<string>>,
				default: () => new Set<string>(),
			},
			origin: { type: Object as PropType<RoomInfo>, default: undefined },
			mentionSupported: { type: Boolean, default: false },
			mentionBusy: {
				type: Object as PropType<Record<string, boolean>>,
				default: () => ({}),
			},
			mentionDone: {
				type: Object as PropType<Record<string, boolean>>,
				default: () => ({}),
			},
			loadOlder: {
				type: Function as PropType<() => Promise<boolean | null>>,
				default: undefined,
			},
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
			pluginActions: {
				type: Array as PropType<ManagerChatActionSnapshot[]>,
				default: () => [],
			},
			pluginActionBusy: {
				type: Object as PropType<Record<string, boolean>>,
				default: () => ({}),
			},
		},
		emits: [
			'reply',
			'copy',
			'expand',
			'to-outbox',
			'quote-selection',
			'add-pending-reply',
			'send-immediate-reply',
			'cancel-queued',
			'retry',
			'start-and-resend',
			'copy-start-command',
			'open-room',
			'open-decision',
			'inject',
			'open-artifact',
			'open-file',
			'draft-with-ai',
			'send-to-agent',
			'create-task',
			'run-plugin-action',
		],
		data() {
			return {
				pinned: true,
				newBelow: 0,
				far: false,
				trackedKey: '',
				gen: 0,
				lastId: undefined as string | undefined,
				firstId: undefined as string | undefined,
				pendingBottom: false,
				olderBusy: false,
				olderDone: false,
				jumping: false,
				jumpTimer: 0,
				highlightedMsgId: null as string | null,
				highlightTimer: 0,
				highlightGen: 0,
				views: new Map<string, { scrollTop: number; pinned: boolean }>(),
				observer: null as ResizeObserver | null,
				selected: null as MessageSelection | null,
				selectionRect: null as SelectionRect | null,
				selectionOffsets: null as {
					startOffset: number;
					endOffset: number;
				} | null,
				replyPopoverMode: null as InlineReplyMode | null,
				selecting: false,
				autoScrollActive: false,
				autoScrollSpeedPx: AUTO_SCROLL_DEFAULT_PX,
				autoScrollRaf: 0,
				autoScrollLastTs: 0,
				autoScrollCarry: 0,
				floatingDateLabel: null as string | null,
				floatingDateVisible: false,
				floatingDateTimer: 0,
				lastProgrammaticScrollTop: null as number | null,
			};
		},
		watch: {
			messages() {
				this.sync();
				void this.$nextTick(() => this.syncHighlights());
			},
			bodyHtml() {
				void this.$nextTick(() => this.syncHighlights());
			},
			pendingReplies: {
				handler() {
					void this.$nextTick(() => this.syncHighlights());
				},
				deep: true,
			},
			roomKey() {
				this.stopAutoScroll();
				this.endPointerSelect();
				this.clearReplyPopover();
				this.clearReplyHighlight();
				this.sync();
				void this.$nextTick(() => this.syncHighlights());
			},
		},
		mounted() {
			document.addEventListener('selectionchange', this.onSelectionChange);
			if (typeof ResizeObserver !== 'undefined') {
				this.observer = new ResizeObserver(() => {
					if (this.pinned && !this.selecting) this.pinEnd();
					else this.syncFar();
				});
				this.observer.observe(this.$refs.inner as Element);
				this.observer.observe(this.$refs.scroll as Element);
			}
			this.sync();
			void this.$nextTick(() => this.syncHighlights());
		},
		beforeUnmount() {
			this.stopAutoScroll();
			this.endPointerSelect();
			document.removeEventListener('selectionchange', this.onSelectionChange);
			this.observer?.disconnect();
			clearTimeout(this.jumpTimer);
			this.clearReplyHighlight();
			clearTimeout(this.floatingDateTimer);
			syncCustomHighlight(`${REPLY_HIGHLIGHT_NAME}-msg`, []);
		},
		methods: {
			setSelected(next: MessageSelection | null) {
				if (!next) {
					if (
						this.replyPopoverMode === 'compose' ||
						this.replyPopoverMode === 'manage'
					)
						return;
					this.selected = null;
					this.selectionRect = null;
					this.selectionOffsets = null;
					this.replyPopoverMode = null;
					return;
				}
				const sel = window.getSelection();
				if (sel && sel.rangeCount === 1 && !sel.isCollapsed) {
					const range = sel.getRangeAt(0);
					const rect =
						typeof range.getBoundingClientRect === 'function'
							? range.getBoundingClientRect()
							: null;
					if (rect && (rect.width > 0 || rect.height > 0)) {
						this.selectionRect = {
							top: rect.top,
							left: rect.left,
							bottom: rect.bottom,
							right: rect.right,
							width: rect.width,
							height: rect.height,
						};
					}
					const msgEl = (this.$el as HTMLElement).querySelector<HTMLElement>(
						`[data-mid="${next.messageId}"] .txt`,
					);
					this.selectionOffsets = msgEl ? rangeTextOffsets(msgEl, range) : null;
				}
				const cur = this.selected;
				if (
					cur &&
					cur.messageId === next.messageId &&
					cur.roomKey === next.roomKey &&
					cur.text === next.text
				) {
					if (!this.replyPopoverMode && this.selectionRect) {
						this.replyPopoverMode = 'pill';
					}
					return;
				}
				this.selected = next;
				this.replyPopoverMode = this.selectionRect ? 'pill' : null;
			},
			clearReplyPopover() {
				this.selected = null;
				this.selectionRect = null;
				this.selectionOffsets = null;
				this.replyPopoverMode = null;
				window.getSelection()?.removeAllRanges();
			},
			buildReplyPayload(comment: string): NewPendingReply | null {
				if (!this.selected) return null;
				const source = this.messages.find(
					(m) => m.id === this.selected?.messageId,
				);
				return {
					kind: 'message',
					roomKey: this.roomKey,
					messageId: this.selected.messageId,
					source,
					excerpt: this.selected.text,
					comment,
					...(this.selectionOffsets ?? {}),
				};
			},
			onAddPendingReply(comment: string) {
				const payload = this.buildReplyPayload(comment);
				if (payload) this.$emit('add-pending-reply', payload);
				this.clearReplyPopover();
			},
			onSendImmediateReply(comment: string) {
				const payload = this.buildReplyPayload(comment);
				if (payload) this.$emit('send-immediate-reply', payload);
				this.clearReplyPopover();
			},
			onAddQuickReply(text: string) {
				quickRepliesStore.add(text);
			},
			onRemoveQuickReply(index: number) {
				quickRepliesStore.remove(index);
			},
			onMoveQuickReply(payload: { from: number; to: number }) {
				quickRepliesStore.move(payload.from, payload.to);
			},
			syncHighlights() {
				const root = this.$el as HTMLElement | undefined;
				if (!root) return;
				const msgReplies = this.pendingReplies.filter(
					(r) =>
						r.kind === 'message' && r.roomKey === this.roomKey && r.messageId,
				);
				if (msgReplies.length === 0) {
					syncCustomHighlight(`${REPLY_HIGHLIGHT_NAME}-msg`, []);
					return;
				}
				const byMsg = new Map<string, PendingReply[]>();
				for (const item of msgReplies) {
					const list = byMsg.get(item.messageId!) ?? [];
					list.push(item);
					byMsg.set(item.messageId!, list);
				}
				const ranges: Range[] = [];
				for (const [mid, items] of byMsg.entries()) {
					const txtEl = root.querySelector<HTMLElement>(
						`[data-mid="${mid}"] .txt`,
					);
					if (!txtEl) continue;
					ranges.push(...findReplyHighlightRanges(txtEl, items));
				}
				syncCustomHighlight(`${REPLY_HIGHLIGHT_NAME}-msg`, ranges);
			},
			onPointerDown(event: PointerEvent) {
				if (event.button !== 0) return;
				const target = event.target instanceof Element ? event.target : null;
				if (
					target?.closest(
						'.selection-action, .reply-float-pill, .reply-inline-popover',
					)
				) {
					return;
				}
				this.selecting = true;
				window.addEventListener('pointerup', this.onWindowPointerEnd);
				window.addEventListener('pointercancel', this.onWindowPointerEnd);
			},
			endPointerSelect() {
				this.selecting = false;
				window.removeEventListener('pointerup', this.onWindowPointerEnd);
				window.removeEventListener('pointercancel', this.onWindowPointerEnd);
			},
			onWindowPointerEnd(event: Event) {
				this.endPointerSelect();
				const target = event.target instanceof Element ? event.target : null;
				if (
					target?.closest(
						'.selection-action, .reply-float-pill, .reply-inline-popover',
					)
				) {
					return;
				}
				const selection = window.getSelection();
				const next = readMessageSelection(
					this.$el as HTMLElement,
					selection,
					this.roomKey,
				);
				if (next) this.setSelected(next);
				else if (
					target?.closest('.txt') ||
					(selection && !selection.isCollapsed)
				)
					this.setSelected(null);
			},
			onSelectionChange() {
				if (this.selecting) return;
				const selection = window.getSelection();
				const next = readMessageSelection(
					this.$el as HTMLElement,
					selection,
					this.roomKey,
				);
				if (next) this.setSelected(next);
				else if (selection && !selection.isCollapsed) this.setSelected(null);
			},
			captureSelection(event: Event) {
				if (this.selecting) {
					if (event.type === 'pointerup') this.onWindowPointerEnd(event);
					return;
				}
				const target = event.target as Element;
				if (!target.closest?.('.txt, .mw')) return;
				const next = readMessageSelection(
					this.$el as HTMLElement,
					window.getSelection(),
					this.roomKey,
				);
				if (next) this.setSelected(next);
				else if (target.closest('.txt')) this.setSelected(null);
			},
			quoteSelected(message: ChatMessage) {
				if (
					!this.selected ||
					this.selected.roomKey !== this.roomKey ||
					this.selected.messageId !== message.id
				)
					return;
				this.$emit('quote-selection', this.selected);
				this.clearReplyPopover();
			},
			clearReplyHighlight() {
				this.highlightGen += 1;
				clearTimeout(this.highlightTimer);
				this.highlightTimer = 0;
				this.highlightedMsgId = null;
			},
			jumpToMessage(id: string): boolean {
				if (!id) return false;
				const scroller = this.$refs.scroll as HTMLElement | undefined;
				if (!scroller) return false;
				const items = scroller.querySelectorAll<HTMLElement>('[data-mid]');
				let target: HTMLElement | null = null;
				for (let i = 0; i < items.length; i += 1) {
					if (items[i].dataset.mid === id) {
						target = items[i];
						break;
					}
				}
				if (!target) return false;
				this.stopAutoScroll();
				this.endJump();
				this.pinned = false;
				if (typeof target.scrollIntoView === 'function') {
					const prefersReducedMotion =
						typeof window !== 'undefined' &&
						typeof window.matchMedia === 'function' &&
						window.matchMedia('(prefers-reduced-motion: reduce)').matches;
					target.scrollIntoView({
						behavior: prefersReducedMotion ? 'auto' : 'smooth',
						block: 'center',
					});
				}
				const token = ++this.highlightGen;
				const applyHighlight = () => {
					if (this.highlightGen !== token) return;
					this.highlightedMsgId = id;
					clearTimeout(this.highlightTimer);
					this.highlightTimer = window.setTimeout(() => {
						if (this.highlightGen !== token) return;
						this.highlightedMsgId = null;
						this.highlightTimer = 0;
					}, REPLY_JUMP_HIGHLIGHT_MS);
				};
				if (this.highlightedMsgId === id) {
					clearTimeout(this.highlightTimer);
					this.highlightTimer = 0;
					this.highlightedMsgId = null;
					void this.$nextTick(applyHighlight);
				} else {
					applyHighlight();
				}
				return true;
			},
			copySelected(message: ChatMessage) {
				if (
					!this.selected ||
					this.selected.roomKey !== this.roomKey ||
					this.selected.messageId !== message.id
				)
					return;
				this.$emit('copy', this.selected.text);
			},
			mentionOf(message: ChatMessage): MentionRef | undefined {
				const m = message.mention;
				if (!m || !mentionRole(message) || mentionRole(message) === 'state')
					return undefined;
				return this.latestMention.get(m.id) ?? m;
			},
			sync() {
				const list = this.messages;
				if (this.roomKey !== this.trackedKey) {
					if (
						this.trackedKey &&
						this.handoffPredecessorKeys.includes(this.trackedKey)
					) {
						const prevKey = this.trackedKey;
						const prevView = this.views.get(prevKey);
						if (prevView) this.views.set(this.roomKey, prevView);
						this.trackedKey = this.roomKey;
						this.shownRooms.add(this.roomKey);
						if (this.selected?.roomKey === prevKey) {
							this.selected = { ...this.selected, roomKey: this.roomKey };
						}
					} else {
						this.switchRoom(list);
					}
				}
				const tail = arrivalsAfter(this.lastId, list);
				const prepended =
					this.firstId !== undefined && list[0]?.id !== this.firstId;
				const before = prepended
					? (this.$refs.scroll as HTMLElement).scrollHeight
					: 0;
				this.lastId = list[list.length - 1]?.id;
				this.firstId = list[0]?.id;
				if (this.pendingBottom) {
					if (list.length) {
						this.pendingBottom = false;
						this.shownRooms.add(this.roomKey);
						this.pinEnd();
					}
					return;
				}
				if (!tail.length && !prepended) return;
				if (this.pinned || tail.some(isOwn)) {
					this.pinEnd();
					return;
				}
				const arrived = tail.filter((m) => !isOwn(m)).length;
				this.newBelow = newBelowCount(this.newBelow, arrived, this.pinned);
				if (prepended) this.anchorOlder(before);
			},
			switchRoom(list: ChatMessage[]) {
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (el && this.trackedKey) {
					this.views.set(this.trackedKey, {
						scrollTop: el.scrollTop,
						pinned: this.pinned,
					});
				}
				const saved = this.views.get(this.roomKey);
				this.enterRoom(list);
				if (this.pendingBottom || !saved) return;
				this.$nextTick(() => {
					const scroller = this.$refs.scroll as HTMLElement | undefined;
					if (!scroller) return;
					scroller.scrollTop = saved.pinned
						? scroller.scrollHeight
						: saved.scrollTop;
					this.lastProgrammaticScrollTop = scroller.scrollTop;
					this.pinned = isNearBottom(scroller);
					this.syncFar();
				});
			},
			enterRoom(list: ChatMessage[]) {
				this.endJump();
				this.hideFloatingDate();
				this.floatingDateLabel = null;
				this.lastProgrammaticScrollTop = null;
				this.trackedKey = this.roomKey;
				this.gen += 1;
				this.olderDone = false;
				this.olderBusy = false;
				this.newBelow = 0;
				this.far = false;
				this.lastId = list[list.length - 1]?.id;
				this.firstId = list[0]?.id;
				this.pendingBottom = !this.shownRooms.has(this.roomKey);
			},
			syncFar() {
				const el = this.$refs.scroll as HTMLElement | undefined;
				this.far = !!el && !this.jumping && isFarFromBottom(el);
			},
			pinEnd() {
				this.pinned = true;
				this.newBelow = 0;
				this.far = false;
				this.$nextTick(() => {
					const el = this.$refs.scroll as HTMLElement | undefined;
					if (el) {
						el.scrollTop = el.scrollHeight;
						this.lastProgrammaticScrollTop = el.scrollTop;
					}
				});
			},
			anchorOlder(before: number) {
				this.$nextTick(() => {
					const el = this.$refs.scroll as HTMLElement | undefined;
					if (el)
						el.scrollTop = anchoredScrollTop(
							el.scrollTop,
							before,
							el.scrollHeight,
						);
				});
			},
			jumpToEnd() {
				this.stopAutoScroll();
				this.hideFloatingDate();
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (!el) return;
				this.jumping = true;
				clearTimeout(this.jumpTimer);
				this.jumpTimer = window.setTimeout(() => this.endJump(), 600);
				this.pinned = true;
				this.newBelow = 0;
				this.far = false;
				el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' });
				el.focus({ preventScroll: true });
			},
			scrollToTop() {
				this.stopAutoScroll();
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (!el) return;
				this.endJump();
				this.pinned = false;
				el.scrollTo({ top: 0, behavior: 'smooth' });
			},
			scrollByStep(direction: 'up' | 'down') {
				this.stopAutoScroll();
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (!el) return;
				this.endJump();
				const step = Math.max(240, Math.round(el.clientHeight * 0.72));
				const delta = direction === 'down' ? step : -step;
				el.scrollBy({ top: delta, behavior: 'smooth' });
			},
			scrollMessage(direction: 'prev' | 'next') {
				this.stopAutoScroll();
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (!el) return;
				const items = Array.from(el.querySelectorAll<HTMLElement>('.mw'));
				if (!items.length) return;
				this.endJump();
				const containerTop = el.getBoundingClientRect().top;
				const tops = items.map(
					(item) =>
						el.scrollTop + (item.getBoundingClientRect().top - containerTop),
				);
				const targetTop = planMessageScroll({
					direction,
					scrollTop: el.scrollTop,
					clientHeight: el.clientHeight,
					scrollHeight: el.scrollHeight,
					tops,
				});
				if (targetTop === null) return;
				this.pinned = false;
				el.scrollTo({ top: targetTop, behavior: 'smooth' });
			},
			startAutoScroll() {
				const el = this.$refs.scroll as HTMLElement | undefined;
				if (!el) return;
				this.endJump();
				if (this.autoScrollActive) return;
				this.autoScrollActive = true;
				this.autoScrollLastTs = 0;
				this.autoScrollCarry = 0;
				const step = (ts: number) => {
					if (!this.autoScrollActive) return;
					const scroller = this.$refs.scroll as HTMLElement | undefined;
					if (!scroller) {
						this.stopAutoScroll();
						return;
					}
					if (this.autoScrollLastTs > 0) {
						const dt = Math.min(0.1, (ts - this.autoScrollLastTs) / 1000);
						this.autoScrollCarry += this.autoScrollSpeedPx * dt;
						const px = Math.floor(this.autoScrollCarry);
						if (px >= 1) {
							this.autoScrollCarry -= px;
							scroller.scrollTop += px;
						}
					}
					this.autoScrollLastTs = ts;
					if (
						scroller.scrollTop + scroller.clientHeight >=
						scroller.scrollHeight - 2
					) {
						this.stopAutoScroll();
						return;
					}
					this.autoScrollRaf = window.requestAnimationFrame(step);
				};
				this.autoScrollRaf = window.requestAnimationFrame(step);
			},
			adjustAutoScrollSpeed(delta: number) {
				this.autoScrollSpeedPx = nextAutoScrollSpeed(
					this.autoScrollSpeedPx,
					delta >= 0 ? 1 : -1,
				);
			},
			stopAutoScroll() {
				if (this.autoScrollRaf) {
					window.cancelAnimationFrame(this.autoScrollRaf);
					this.autoScrollRaf = 0;
				}
				this.autoScrollActive = false;
				this.autoScrollLastTs = 0;
				this.autoScrollCarry = 0;
			},
			endJump() {
				this.jumping = false;
				clearTimeout(this.jumpTimer);
			},
			hideFloatingDate() {
				clearTimeout(this.floatingDateTimer);
				this.floatingDateTimer = 0;
				this.floatingDateVisible = false;
			},
			updateFloatingDate(el: HTMLElement) {
				const topTs = findTopVisibleMessageTsInDom(el);
				const label =
					topTs !== null
						? formatFloatingDate(topTs, this.now, {
								yesterday: this.$t('manager.messages.yesterday'),
							})
						: null;
				if (!label) {
					this.hideFloatingDate();
					return;
				}
				this.floatingDateLabel = label;
				this.floatingDateVisible = true;
				clearTimeout(this.floatingDateTimer);
				this.floatingDateTimer = window.setTimeout(() => {
					this.floatingDateVisible = false;
					this.floatingDateTimer = 0;
				}, FLOATING_DATE_HIDE_MS);
			},
			onScroll(e: Event) {
				const el = e.target as HTMLElement;
				const near = isNearBottom(el);
				if (this.jumping) {
					if (near) this.endJump();
					return;
				}
				this.pinned = near;
				if (near) this.newBelow = 0;
				this.syncFar();
				if (
					this.lastProgrammaticScrollTop !== null &&
					Math.abs(el.scrollTop - this.lastProgrammaticScrollTop) <= 1
				) {
					this.lastProgrammaticScrollTop = null;
				} else {
					this.lastProgrammaticScrollTop = null;
					this.updateFloatingDate(el);
				}
				if (
					this.loadOlder &&
					shouldLoadOlder(el.scrollTop, this.olderBusy, this.olderDone)
				) {
					void this.fetchOlder(this.loadOlder);
				}
			},
			async fetchOlder(loadOlder: () => Promise<boolean | null>) {
				const gen = this.gen;
				this.olderBusy = true;
				let grew: boolean | null;
				try {
					grew = await loadOlder();
				} catch {
					grew = null;
				}
				if (gen !== this.gen) return;
				if (grew === false) this.olderDone = true;
				this.olderBusy = false;
			},
		},
		computed: {
			quickReplies(): string[] {
				return quickRepliesStore.items;
			},
			liveCalls(): ToolCall[] {
				return this.activity?.calls?.slice(-LIVE_CALLS) ?? [];
			},
			working(): boolean {
				return this.activity?.state === 'working';
			},
			latestMention(): Map<string, MentionRef> {
				return latestMentions(this.messages);
			},
			rows(): MessageRow[] {
				return buildRows(this.messages, this.now, {
					today: this.$t('manager.messages.today'),
					yesterday: this.$t('manager.messages.yesterday'),
				});
			},
		},
	});
</script>
