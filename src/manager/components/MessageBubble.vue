<template>
	<div v-if="isSystem" class="sys" :data-ts="message.ts_ms">
		<span>{{ message.body_md }}</span>
	</div>
	<div
		v-else
		:class="[
			'mw',
			{
				flash: message.fresh,
				'reply-jump-highlight': highlighted,
				'has-selection': !!selectedText,
			},
		]"
		:data-mid="message.id"
		:data-ts="message.ts_ms"
		tabindex="0"
	>
		<div v-if="isOwner" class="msg owner">
			<div class="bubble">
				<div
					v-if="replyTo"
					class="qt"
					:role="canJumpToReply ? 'button' : undefined"
					:tabindex="canJumpToReply ? 0 : undefined"
					:aria-label="jumpToReplyLabel"
					:title="jumpToReplyLabel"
					@click="onReplyQuoteClick($event)"
					@keydown.enter.prevent="onReplyQuoteClick()"
					@keydown.space.prevent="onReplyQuoteClick()"
				>
					<b>{{ labelOf(replyTo) }}</b
					><span>{{ truncate(replyTo.body_md, 90) }}</span>
				</div>
				<SecretDropCard v-if="message.secret_drop" :message="message" />
				<template v-else>
					<MessageAttachments
						:items="message.attachments"
						:room="message.room"
					/>
					<div
						v-if="html"
						class="txt"
						v-html="ownerHtml"
						@click="onBodyClick"
						@contextmenu="onBodyContextMenu"
					></div>
					<div v-else class="txt plain">{{ message.body_md }}</div>
				</template>
			</div>
			<div class="meta">
				<time :datetime="isoTime" :title="fullTime">{{ clock }}</time>
				<template v-if="queued">
					<span :title="$t('manager.messages.queuedHint')">{{
						queuedText
					}}</span>
					<button
						type="button"
						class="qcancel"
						@click="$emit('cancel-queued', message.id)"
					>
						{{ $t('manager.messages.cancelQueued') }}
					</button>
				</template>
				<span
					v-if="deliveryText"
					:class="['dlv', delivery && `dlv-${delivery.state}`]"
					role="status"
					>{{ deliveryText }}</span
				>
				<button
					v-if="showStartAndResend"
					type="button"
					class="qcancel pri"
					:disabled="managerStartBusy"
					@click="$emit('start-and-resend', message.id)"
				>
					{{
						managerStartBusy
							? $t('manager.startManager.starting')
							: $t('manager.startManager.startAndResend')
					}}
				</button>
				<button
					v-else-if="showCopyStartCommand"
					type="button"
					class="qcancel"
					@click="$emit('copy-start-command')"
				>
					{{ $t('manager.startManager.copyCommand') }}
				</button>
				<button
					v-if="showRetry && !showStartAndResend"
					type="button"
					class="qcancel"
					:title="
						delivery?.state === 'unconfirmed'
							? $t('manager.messages.delivery.resendHint')
							: undefined
					"
					@click="$emit('retry', message.id)"
				>
					{{
						delivery?.state === 'unconfirmed'
							? $t('manager.messages.delivery.resend')
							: $t('manager.messages.delivery.retry')
					}}
				</button>
				<div class="macts">
					<button
						v-if="selectedText"
						type="button"
						class="selection-action"
						:aria-label="$t('manager.messages.copySelection')"
						:title="$t('manager.messages.copySelection')"
						@mousedown.prevent
						@click="$emit('copy-selection')"
					>
						{{ $t('manager.messages.copySelection') }}
					</button>
					<button
						v-if="selectedText"
						type="button"
						class="selection-action"
						:aria-label="$t('manager.messages.quoteSelection')"
						:title="$t('manager.messages.quoteSelection')"
						@mousedown.prevent
						@click="$emit('quote-selection')"
					>
						{{ $t('manager.messages.quoteSelection') }}
					</button>
					<button
						type="button"
						:aria-label="$t('manager.messages.copy')"
						:title="$t('manager.messages.copy')"
						@click="$emit('copy', message.body_md)"
					>
						<Icon name="copy" />
					</button>
					<button
						v-if="canExpand"
						type="button"
						:aria-label="$t('manager.messages.expand')"
						:title="$t('manager.messages.expand')"
						@click="$emit('expand', message)"
					>
						<Icon name="expand" />
					</button>
					<button
						type="button"
						:aria-label="$t('manager.messages.reply')"
						:title="$t('manager.messages.reply')"
						@click="$emit('reply', message)"
					>
						<Icon name="reply" />
					</button>
					<template v-if="isPluginMessage">
						<button
							type="button"
							class="bridge-action"
							data-testid="msg-action-draft-ai"
							:aria-label="$t('manager.messages.pluginActions.draftWithAi')"
							:title="$t('manager.messages.pluginActions.draftWithAiHint')"
							@click="$emit('draft-with-ai', message)"
						>
							<Icon name="sparkle" />
							<span>{{
								$t('manager.messages.pluginActions.draftWithAi')
							}}</span>
						</button>
						<button
							type="button"
							class="bridge-action"
							data-testid="msg-action-send-agent"
							:aria-label="$t('manager.messages.pluginActions.sendToAgent')"
							:title="$t('manager.messages.pluginActions.sendToAgentHint')"
							@click="$emit('send-to-agent', message)"
						>
							<Icon name="forward" />
							<span>{{
								$t('manager.messages.pluginActions.sendToAgent')
							}}</span>
						</button>
						<button
							type="button"
							class="bridge-action"
							data-testid="msg-action-create-task"
							:aria-label="$t('manager.messages.pluginActions.createTask')"
							:title="$t('manager.messages.pluginActions.createTaskHint')"
							@click="$emit('create-task', message)"
						>
							<Icon name="task" />
							<span>{{ $t('manager.messages.pluginActions.createTask') }}</span>
						</button>
					</template>
					<button
						v-for="action in visiblePluginActions"
						:key="action.id"
						type="button"
						class="plugin-action"
						:data-testid="`plugin-action-${action.id}`"
						:aria-label="action.title"
						:title="action.title"
						:disabled="isPluginActionBusy(action)"
						@click="$emit('run-plugin-action', { action, message })"
					>
						<Icon v-if="hasIcon(action.icon)" :name="action.icon!" />
						<span>{{ action.title }}</span>
					</button>
				</div>
			</div>
		</div>
		<div v-else :class="['msg', 'mgr', { grouped }]">
			<Avatar
				v-if="!grouped"
				:agent="message.author.agent"
				:manager="isManagerAuthor"
			/>
			<span v-else class="av-spacer"></span>
			<div class="body">
				<div v-if="!grouped" class="who">{{ labelOf(message) }}</div>
				<div :class="isDecision ? 'dwrap' : 'bubble abub'">
					<div
						v-if="replyTo"
						class="qt"
						:role="canJumpToReply ? 'button' : undefined"
						:tabindex="canJumpToReply ? 0 : undefined"
						:aria-label="jumpToReplyLabel"
						:title="jumpToReplyLabel"
						@click="onReplyQuoteClick($event)"
						@keydown.enter.prevent="onReplyQuoteClick()"
						@keydown.space.prevent="onReplyQuoteClick()"
					>
						<b>{{ labelOf(replyTo) }}</b
						><span>{{ truncate(replyTo.body_md, 90) }}</span>
					</div>
					<div v-if="isDecision" data-no-number>
						<slot name="decision" :message="message"></slot>
					</div>
					<SecretDropCard v-else-if="message.secret_drop" :message="message" />
					<ArtifactCard
						v-else-if="message.artifact"
						:card="message.artifact"
						@open="$emit('open-artifact', $event)"
					/>
					<template v-else>
						<MessageAttachments
							:items="message.attachments"
							:room="message.room"
						/>
						<div
							v-if="html"
							class="txt"
							v-html="copyableHtml"
							@click="onBodyClick"
							@contextmenu="onBodyContextMenu"
						></div>
						<div v-else class="txt plain">{{ message.body_md }}</div>
					</template>
				</div>
				<div class="meta">
					<time :datetime="isoTime" :title="fullTime">{{ clock }}</time>
					<div class="macts">
						<button
							v-if="canSpeak"
							type="button"
							:aria-pressed="speaking ? 'true' : 'false'"
							:aria-label="speakLabel"
							:title="speakTitle"
							@click="onSpeak"
						>
							<Icon :name="speaking ? 'stop' : 'speak'" />
						</button>
						<button
							v-if="selectedText"
							type="button"
							class="selection-action"
							:aria-label="$t('manager.messages.copySelection')"
							:title="$t('manager.messages.copySelection')"
							@mousedown.prevent
							@click="$emit('copy-selection')"
						>
							{{ $t('manager.messages.copySelection') }}
						</button>
						<button
							v-if="selectedText"
							type="button"
							class="selection-action"
							:aria-label="$t('manager.messages.quoteSelection')"
							:title="$t('manager.messages.quoteSelection')"
							@mousedown.prevent
							@click="$emit('quote-selection')"
						>
							{{ $t('manager.messages.quoteSelection') }}
						</button>
						<button
							type="button"
							:aria-label="$t('manager.messages.copy')"
							:title="$t('manager.messages.copy')"
							@click="$emit('copy', message.body_md)"
						>
							<Icon name="copy" />
						</button>
						<button
							v-if="canExpand"
							type="button"
							:aria-label="$t('manager.messages.expand')"
							:title="$t('manager.messages.expand')"
							@click="$emit('expand', message)"
						>
							<Icon name="expand" />
						</button>
						<button
							type="button"
							:aria-label="$t('manager.messages.reply')"
							:title="$t('manager.messages.reply')"
							@click="$emit('reply', message)"
						>
							<Icon name="reply" />
						</button>
						<template v-if="isPluginMessage">
							<button
								type="button"
								class="bridge-action"
								data-testid="msg-action-draft-ai"
								:aria-label="$t('manager.messages.pluginActions.draftWithAi')"
								:title="$t('manager.messages.pluginActions.draftWithAiHint')"
								@click="$emit('draft-with-ai', message)"
							>
								<Icon name="sparkle" />
								<span>{{
									$t('manager.messages.pluginActions.draftWithAi')
								}}</span>
							</button>
							<button
								type="button"
								class="bridge-action"
								data-testid="msg-action-send-agent"
								:aria-label="$t('manager.messages.pluginActions.sendToAgent')"
								:title="$t('manager.messages.pluginActions.sendToAgentHint')"
								@click="$emit('send-to-agent', message)"
							>
								<Icon name="forward" />
								<span>{{
									$t('manager.messages.pluginActions.sendToAgent')
								}}</span>
							</button>
							<button
								type="button"
								class="bridge-action"
								data-testid="msg-action-create-task"
								:aria-label="$t('manager.messages.pluginActions.createTask')"
								:title="$t('manager.messages.pluginActions.createTaskHint')"
								@click="$emit('create-task', message)"
							>
								<Icon name="task" />
								<span>{{
									$t('manager.messages.pluginActions.createTask')
								}}</span>
							</button>
						</template>
						<button
							v-for="action in visiblePluginActions"
							:key="action.id"
							type="button"
							class="plugin-action"
							:data-testid="`plugin-action-${action.id}`"
							:aria-label="action.title"
							:title="action.title"
							:disabled="isPluginActionBusy(action)"
							@click="$emit('run-plugin-action', { action, message })"
						>
							<Icon v-if="hasIcon(action.icon)" :name="action.icon!" />
							<span>{{ action.title }}</span>
						</button>
					</div>
				</div>
				<details
					v-if="tools?.length"
					class="tools"
					:open="toolsOpen"
					@toggle="onToolsToggle"
				>
					<summary>
						{{ $t('manager.activity.toolsUsed', { count: tools.length }) }}
					</summary>
					<ToolCallList v-if="calls?.length" :calls="calls" />
					<ul v-else>
						<li v-for="(tool, i) in tools" :key="i">{{ tool }}</li>
					</ul>
				</details>
				<div v-if="showVoice && !pack.installed" class="voice">
					<template v-if="pack.installing">
						<span>{{
							$t('manager.messages.voiceDownloading', {
								percent: voicePercent,
							})
						}}</span>
						<button type="button" @click="pack.cancel()">
							{{ $t('manager.messages.cancelVoiceDownload') }}
						</button>
					</template>
					<template v-else>
						<span v-if="pack.error">{{
							$t('manager.messages.voiceDownloadFailed', { language })
						}}</span>
						<button
							type="button"
							:title="$t('manager.messages.voiceOnDevice')"
							@click="pack.install()"
						>
							{{
								$t('manager.messages.downloadVoice', {
									language,
									size: voiceSizeMb,
								})
							}}
						</button>
					</template>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import type { ManagerChatActionSnapshot } from '@/pluginSystem/host';
	import { desktopPlatform, isDesktopApp } from '@/utils/desktop';
	import { defineComponent, type PropType } from 'vue';
	import { highlightAttachmentRefs } from '../attachmentChips';
	import {
		peekDecisionCardTitle,
		prefetchDecisionCardTitlesFromHtml,
		resolveDecisionCardPrefix,
	} from '../decisionCardTitles';
	import {
		canRetry,
		isNoManagerError,
		isQueuedWhy,
		REVOKE_PENDING_REASON,
		SEND_TIMEOUT_REASON,
		type Delivery,
	} from '../delivery';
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
		type CopyLabels,
	} from '../format';
	import {
		handleOpenInClick,
		handleOpenInContextMenu,
		openApps,
		type OpenInScope,
	} from '../openInApp';
	import { openChatLink } from '../openLink';
	import { extractClickableFilePath } from '../silentFiles';
	import { dialogRefOf } from '../dialogRefs';
	import { pluginActionKey, pluginActionsForMessage } from '../pluginBridge';
	import { hasPollQuestions } from '../pollCards';
	import { hasOutput } from '../toolOutput';
	import { externalVoice } from '../tts/externalVoice';
	import { prepareSpeech } from '../tts/prepareText';
	import { speaker } from '../tts/speaker';
	import { voicePacks } from '../tts/voicePack';
	import type { ChatMessage, ToolCall } from '../types';
	import ArtifactCard from './ArtifactCard.vue';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import MessageAttachments from './MessageAttachments.vue';
	import SecretDropCard from './SecretDropCard.vue';
	import ToolCallList from './ToolCallList.vue';
	import {
		authorLabel,
		formatClock,
		ICONS,
		isOwnerMessage,
		truncate,
	} from './viewHelpers';

	export default defineComponent({
		name: 'ManagerMessageBubble',
		components: {
			ArtifactCard,
			Avatar,
			Icon,
			MessageAttachments,
			SecretDropCard,
			ToolCallList,
		},
		props: {
			selectedText: { type: String, default: '' },
			roomLocal: { type: Boolean, default: false },
			roomCwd: { type: String, default: undefined },
			message: { type: Object as PropType<ChatMessage>, required: true },
			html: { type: String, default: undefined },
			replyTo: { type: Object as PropType<ChatMessage>, default: undefined },
			highlighted: { type: Boolean, default: false },
			grouped: { type: Boolean, default: false },
			queued: { type: Boolean, default: false },
			queuedWhy: { type: String, default: undefined },
			tools: { type: Array as PropType<string[]>, default: undefined },
			calls: { type: Array as PropType<ToolCall[]>, default: undefined },
			delivery: { type: Object as PropType<Delivery>, default: undefined },
			deliveryWho: { type: String, default: '' },
			deliveryMachine: { type: String, default: '' },
			managerRunning: { type: Boolean, default: false },
			managerStartBusy: { type: Boolean, default: false },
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
			'jump-to-message',
			'copy',
			'expand',
			'to-outbox',
			'copy-selection',
			'quote-selection',
			'cancel-queued',
			'retry',
			'start-and-resend',
			'copy-start-command',
			'open-artifact',
			'open-file',
			'open-decision',
			'open-room',
			'draft-with-ai',
			'send-to-agent',
			'create-task',
			'run-plugin-action',
		],
		data() {
			return { externalVoice, toolsOpenSet: null as boolean | null };
		},
		watch: {
			html: {
				immediate: true,
				handler(value: string | undefined) {
					prefetchDecisionCardTitlesFromHtml(value);
				},
			},
		},
		mounted() {
			if (this.voiceEligible && !this.pack.statusRequested) {
				this.pack.statusRequested = true;
				void this.pack.refresh();
			}
		},
		computed: {
			toolsOpen(): boolean {
				return this.toolsOpenSet ?? !!this.calls?.some(hasOutput);
			},
			canJumpToReply(): boolean {
				return Boolean(this.replyTo?.id);
			},
			jumpToReplyLabel(): string | undefined {
				if (!this.canJumpToReply || !this.replyTo) return undefined;
				return this.$t('manager.messages.jumpToReplied', {
					who: this.labelOf(this.replyTo),
				});
			},
			showOutboxAction(): boolean {
				const p = desktopPlatform();
				return isDesktopApp() && (p === 'macos' || p === 'linux');
			},
			showRetry(): boolean {
				return canRetry(this.delivery) && !this.message.mention;
			},
			isNoManagerFailure(): boolean {
				return (
					this.showRetry &&
					!this.managerRunning &&
					this.message.room.kind === 'manager' &&
					this.delivery?.state === 'failed' &&
					isNoManagerError(this.delivery.reason)
				);
			},
			showStartAndResend(): boolean {
				return this.isNoManagerFailure && this.roomLocal;
			},
			showCopyStartCommand(): boolean {
				return this.isNoManagerFailure && !this.roomLocal;
			},
			queuedText(): string {
				return isQueuedWhy(this.queuedWhy)
					? this.$t(`manager.messages.queuedWhy.${this.queuedWhy}`)
					: this.$t('manager.messages.queued');
			},
			deliveryText(): string {
				const d = this.delivery;
				if (!d) return '';
				if (d.retried) return this.$t('manager.messages.delivery.retried');
				if (d.state === 'failed' && d.reason === SEND_TIMEOUT_REASON)
					return this.$t('manager.messages.delivery.sendTimeout');
				if (d.state === 'failed' && d.reason === REVOKE_PENDING_REASON)
					return this.$t('manager.messages.delivery.revokePending', {
						machine: this.deliveryMachine,
					});
				if (d.state === 'failed' && d.reason)
					return this.$t('manager.messages.delivery.failedReason', {
						reason: d.reason,
					});
				if (d.state === 'queued' && isQueuedWhy(d.reason))
					return this.$t(`manager.messages.queuedWhy.${d.reason}`);
				return this.$t(`manager.messages.delivery.${d.state}`, {
					who: this.deliveryWho,
				});
			},
			voiceEligible(): boolean {
				return (
					!this.isSystem &&
					!this.isOwner &&
					!this.isDecision &&
					this.message.body_md.trim().length > 0
				);
			},
			voiceLang(): 'en' | 'ru' {
				return prepareSpeech(this.message.body_md).lang;
			},
			pack() {
				return voicePacks[this.voiceLang];
			},
			language(): string {
				return this.$t(`manager.messages.languageName.${this.voiceLang}`);
			},
			showVoice(): boolean {
				return this.voiceEligible && this.pack.supported;
			},
			voiceSizeMb(): number {
				return Math.round(this.pack.sizeBytes / 1024 / 1024);
			},
			voicePercent(): number {
				return Math.round(this.pack.progress * 100);
			},
			isSystem(): boolean {
				return (
					this.message.author.kind === 'system' ||
					(this.message.kind !== 'text' && this.message.kind !== 'decision')
				);
			},
			isOwner(): boolean {
				return isOwnerMessage(this.message);
			},
			isDecision(): boolean {
				return (
					this.message.kind === 'decision' ||
					hasPollQuestions(this.message) ||
					!!dialogRefOf(this.message)
				);
			},
			isManagerAuthor(): boolean {
				return this.message.author.kind === 'manager';
			},
			isPluginMessage(): boolean {
				return this.message.room.kind === 'plugin';
			},
			visiblePluginActions(): ManagerChatActionSnapshot[] {
				return pluginActionsForMessage(this.pluginActions, this.message);
			},
			clock(): string {
				return formatClock(this.message.ts_ms);
			},
			isoTime(): string {
				const d = new Date(this.message.ts_ms);
				return Number.isNaN(d.getTime()) ? '' : d.toISOString();
			},
			fullTime(): string {
				return new Date(this.message.ts_ms).toLocaleString(undefined, {
					weekday: 'short',
					day: 'numeric',
					month: 'short',
					year: 'numeric',
					hour: '2-digit',
					minute: '2-digit',
					second: '2-digit',
				});
			},
			canExpand(): boolean {
				return (
					!this.isDecision &&
					!this.message.secret_drop &&
					(this.message.body_md.trim().length > 0 ||
						(this.message.attachments?.length ?? 0) > 0)
				);
			},
			canSpeak(): boolean {
				return (
					this.message.room.kind !== 'plugin' &&
					!this.isOwner &&
					!this.isDecision &&
					this.message.body_md.trim().length > 0 &&
					speaker.available
				);
			},
			speaking(): boolean {
				return speaker.speakingId === this.message.id;
			},
			speakLabel(): string {
				return this.speaking
					? this.$t('manager.messages.stopSpeaking')
					: this.$t('manager.messages.speak');
			},
			speakTitle(): string {
				if (speaker.errorId !== this.message.id) return this.speakLabel;
				if (speaker.error === 'no-voice')
					return this.$t('manager.messages.noVoice');
				if (speaker.error?.startsWith('external-')) {
					const reason = this.externalVoice.health?.lastError;
					const base = this.$t('manager.messages.externalVoiceFailed');
					return reason ? `${base}: ${reason}` : base;
				}
				return this.$t('manager.messages.speakFailed');
			},
			linkCopyLabels(): CopyLabels {
				return {
					copy: this.$t('manager.messages.copyLink'),
					copied: this.$t('manager.messages.linkCopied'),
				};
			},
			openInScope(): OpenInScope {
				const supported = openApps.value?.supported === true;
				return { links: supported, paths: supported && this.roomLocal };
			},
			openInButtons() {
				return {
					...this.openInScope,
					label: this.$t('manager.openIn.trigger'),
				};
			},
			ownerHtml(): string | undefined {
				return this.html
					? addDecisionCardPills(
							highlightAttachmentRefs(
								addLinkCopyButtons(
									this.html,
									this.linkCopyLabels,
									this.openInButtons,
								),
								this.message.attachments,
							),
							this.$t('manager.decision.openCard'),
							peekDecisionCardTitle,
							resolveDecisionCardPrefix,
						)
					: undefined;
			},
			copyableHtml(): string | undefined {
				return this.html
					? addDecisionCardPills(
							highlightAttachmentRefs(
								addLinkCopyButtons(
									addCopyButtons(this.html, {
										copy: this.$t('manager.messages.copy'),
										copied: this.$t('manager.messages.copied'),
										wrap: this.$t('manager.messages.wrap'),
										outbox: this.showOutboxAction
											? this.$t('outbox.mini.toOutbox')
											: undefined,
									}),
									this.linkCopyLabels,
									this.openInButtons,
								),
								this.message.attachments,
							),
							this.$t('manager.decision.openCard'),
							peekDecisionCardTitle,
							resolveDecisionCardPrefix,
						)
					: undefined;
			},
		},
		methods: {
			onToolsToggle(e: Event) {
				this.toolsOpenSet = (e.target as HTMLDetailsElement).open;
			},
			truncate,
			onReplyQuoteClick(e?: MouseEvent) {
				if (!this.replyTo?.id) return;
				if (e) {
					const selection = window.getSelection();
					if (selection && !selection.isCollapsed) return;
				}
				this.$emit('jump-to-message', this.replyTo.id);
			},
			onSpeak() {
				speaker.toggle(this.message.id, this.message.body_md);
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
				if (this.roomLocal && this.roomCwd) {
					const selection = window.getSelection();
					if (!selection || selection.isCollapsed) {
						const filePath = extractClickableFilePath(target, this.roomCwd);
						if (filePath) {
							e.preventDefault();
							e.stopPropagation();
							this.$emit('open-file', filePath);
							return;
						}
					}
				}
				const outboxBtn = target.closest<HTMLElement>('.blk-outbox');
				if (outboxBtn) {
					const text = copyBlockText(outboxBtn.closest('.blk'));
					if (text) this.$emit('to-outbox', { message: this.message, text });
					return;
				}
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
				const tmgrChip = target.closest<HTMLElement>('a[data-tmgr]');
				const tmgrHref = tmgrChip?.getAttribute('data-tmgr')?.trim() ?? '';
				const roomMatch =
					/^tmgr:\/\/room\/(mx_[0-9a-f]{1,61})\/(s_[a-z0-9]{10})$/.exec(
						tmgrHref,
					);
				if (roomMatch) {
					e.preventDefault();
					this.$emit('open-room', {
						kind: 'session',
						machine: roomMatch[1],
						session: roomMatch[2],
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
			onBodyContextMenu(e: MouseEvent) {
				handleOpenInContextMenu(e, this.openInScope);
			},
			labelOf(m: ChatMessage): string {
				return authorLabel(
					m.author,
					(k) => this.$t(k),
					m.user_turn,
					m.room.kind,
				);
			},
			hasIcon(name?: string): boolean {
				return Boolean(name && ICONS[name]);
			},
			isPluginActionBusy(action: ManagerChatActionSnapshot): boolean {
				return Boolean(
					this.pluginActionBusy[
						pluginActionKey(action.pluginId, action.id, this.message.id)
					],
				);
			},
		},
	});
</script>
