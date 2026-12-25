<template>
	<section class="card">
		<div class="meta">
			<span class="tag" :class="'t-' + card.kind">{{
				kindLabel(card.kind)
			}}</span>
			<span class="tag src">{{ sourceLabel(card) }}</span>
			<span
				v-if="priority"
				class="tag prio"
				:class="'p-' + card.priority"
				data-priority
				>{{ priority }}</span
			>
			<button
				type="button"
				class="tag chat-link"
				data-open-chat
				:disabled="!card.source.runner_session"
				:title="card.source.runner_session ? '' : $t('decisions.card.noChat')"
				@click="openChat"
			>
				{{ $t('decisions.card.openChat') }}
			</button>
			<button
				type="button"
				class="tag status-check"
				:class="{ sent: checkStatusState === 'sent' }"
				data-check-status
				:disabled="!canCheckStatus || checkStatusState !== 'idle'"
				:title="checkStatusTooltip"
				@click="checkStatus"
			>
				<span aria-hidden="true">{{
					checkStatusState === 'sent' ? '✓' : '↻'
				}}</span>
				{{ checkStatusLabel }}
			</button>
			<button
				v-if="mode !== 'final'"
				type="button"
				class="tag split-card"
				:class="{
					active: splitOpen && splitState === 'idle',
					sent: splitState === 'sent',
				}"
				data-split-card
				:aria-expanded="splitOpen"
				:disabled="!canSplit || splitState !== 'idle'"
				:title="splitTooltip"
				@click="toggleSplit"
			>
				<span aria-hidden="true">{{ splitState === 'sent' ? '✓' : '⑂' }}</span>
				{{ splitLabel }}
			</button>
			<span v-if="chatError" class="tag gone" role="alert">{{
				chatError
			}}</span>
			<span v-if="checkStatusError" class="tag gone" role="alert">{{
				checkStatusError
			}}</span>
			<span v-if="splitError" class="tag gone" role="alert">{{
				splitError
			}}</span>
			<span v-if="card.session_gone" class="tag gone">{{
				$t('decisions.card.sessionEnded')
			}}</span>
			<span
				v-if="card.blocking && mode !== 'final' && !card.session_gone"
				class="tag blocking"
				>{{ $t('decisions.card.agentWaiting') }}</span
			>
			<span
				v-if="listen"
				class="tag listen"
				:class="listenState"
				:title="listenHint ?? undefined"
				data-listen
				>{{ listen }}</span
			>
			<span
				v-if="card.updated_ms"
				class="upd"
				:title="messageFullLabel(card.updated_ms)"
				>{{
					$t('decisions.card.updatedAt', {
						time: updatedLabel(card.updated_ms),
					})
				}}</span
			>
			<span
				v-else-if="card.created_ms"
				class="upd"
				:title="messageFullLabel(card.created_ms)"
				>{{ updatedLabel(card.created_ms) }}</span
			>
			<span v-if="position > 0">{{
				$t('decisions.card.position', { position, total })
			}}</span>
		</div>
		<div
			v-if="splitOpen && mode !== 'final'"
			class="split-bar"
			data-split-popover
			role="region"
			:aria-label="$t('decisions.card.splitTitle')"
		>
			<input
				ref="splitHintInput"
				v-model="splitHint"
				type="text"
				class="split-input"
				data-split-hint
				:maxlength="SPLIT_HINT_MAX_LENGTH"
				:disabled="splitState !== 'idle'"
				:placeholder="$t('decisions.card.splitHintPlaceholder')"
				@keydown="onSplitHintKey"
			/>
			<button
				type="button"
				class="btn pri split-send"
				data-split-send
				:disabled="!canSplit || splitState !== 'idle'"
				@click="sendSplit"
			>
				{{ splitSendLabel }}
			</button>
			<button
				type="button"
				class="btn split-cancel"
				data-split-cancel
				:disabled="splitState === 'sending'"
				@click="closeSplit"
			>
				{{ $t('decisions.card.splitCancel') }}
			</button>
		</div>
		<h1>{{ card.title }}</h1>
		<div v-if="contextHtml" class="ctx-copyable">
			<CopyButton :text="card.context ?? ''" />
			<div class="md" @click="onContextClick" v-html="contextHtml"></div>
		</div>
		<div v-if="sections.length" class="links">
			<div v-for="section in sections" :key="section.title" class="lg">
				<span class="lh">{{ section.title }}</span>
				<template v-for="entry in section.entries" :key="entry.url">
					<button
						v-if="isHttpUrl(entry.url)"
						type="button"
						class="chip"
						:title="entry.url"
						@click="openLink(entry.url)"
					>
						{{ entry.label }}
					</button>
					<span v-else class="chip">{{ entry.label }}</span>
				</template>
			</div>
		</div>
		<div v-if="card.facts.length" class="facts">
			<div
				v-for="(fact, index) in card.facts"
				:key="index"
				class="fact"
				:class="fact.state"
			>
				<span class="ic">{{ FACT_GLYPH[fact.state] }}</span>
				<span>{{ fact.text }}</span>
				<button
					v-if="fact.link && isHttpUrl(fact.link)"
					type="button"
					class="chip"
					:title="fact.link"
					@click="openLink(fact.link)"
				>
					{{ linkLabel(fact.link) }}
				</button>
				<span v-else-if="fact.link" class="chip">{{
					linkLabel(fact.link)
				}}</span>
			</div>
		</div>

		<ActionPanel
			v-if="card.action"
			:key="card.id + ':' + card.updated_ms"
			:card="card"
			:pending="pending"
			@answer="$emit('answer', $event)"
			@open-link="openLink"
			@undo="$emit('undo')"
		/>

		<div v-if="delivery" class="notice">{{ delivery }}</div>
		<div v-if="unpicked" class="notice unpicked">{{ unpicked }}</div>
		<div v-if="reopened" class="notice reopened" data-reopened>
			{{ reopened }}
		</div>

		<div v-if="mode === 'final'" class="notice final">
			<div class="what">{{ finalTitle }}</div>
			<ul v-if="finalChoices.length" class="final-choices">
				<li v-for="choice in finalChoices" :key="choice.id">
					<span class="final-choice">{{ choice.label }}</span>
					<div v-if="choice.note" class="final-choice-note">
						{{ choice.note }}
					</div>
				</li>
			</ul>
			<div v-if="finalDetail">{{ finalDetail }}</div>
			<div v-if="card.withdrawn && unsentText" class="withdrawn-draft">
				<div class="withdrawn-draft-head">
					<span>{{ $t('decisions.card.withdrawnDraft') }}</span>
					<CopyButton :text="unsentText" />
				</div>
				<div class="withdrawn-draft-text">{{ unsentText }}</div>
			</div>
		</div>

		<template v-else-if="!card.action">
			<div
				v-if="pending"
				class="pending-bar"
				data-pending-bar
				role="status"
				aria-live="polite"
			>
				<span class="pending-bar-text">{{
					$t('decisions.pending.sendingIn', {
						seconds: pending.remainingSeconds,
					})
				}}</span>
				<button
					type="button"
					class="btn pending-undo"
					data-undo-btn
					@click="$emit('undo')"
				>
					{{ $t('decisions.pending.undo') }}
				</button>
			</div>
			<div v-if="card.question" class="q">{{ card.question }}</div>

			<div v-if="mode === 'dismiss-only'" class="notice">
				{{ $t('decisions.card.dismissOnly') }}
				<div style="margin-top: 10px">
					<button
						type="button"
						class="btn"
						:disabled="Boolean(pending) || submitting"
						@click="$emit('answer', { dismissed: true })"
					>
						{{ $t('decisions.card.dismiss') }} <kbd>X</kbd>
					</button>
				</div>
			</div>

			<template v-else>
				<p v-if="selectionCleared" class="sel-cleared" role="status">
					{{ $t('decisions.card.selectionCleared') }}
				</p>
				<div v-if="canMultiSelect" class="opt-toolbar">
					<button
						type="button"
						class="multi-toggle"
						:class="{ on: multiMode }"
						data-multi-toggle
						:aria-pressed="multiMode"
						:disabled="Boolean(pending) || submitting"
						@click="toggleMultiMode"
					>
						{{
							multiMode
								? $t('decisions.card.selectSingle')
								: $t('decisions.card.selectMultiple')
						}}
					</button>
				</div>
				<div
					v-for="(option, index) in card.options"
					:key="option.id"
					class="optw"
				>
					<div
						class="opt"
						:class="{
							sel: multiMode
								? isMultiSelected(option.id)
								: option.id === selected,
							'opt-multi': multiMode,
							'opt-disabled': Boolean(pending),
						}"
						:role="multiMode ? 'checkbox' : 'button'"
						:aria-checked="multiMode ? isMultiSelected(option.id) : undefined"
						:aria-disabled="pending ? 'true' : undefined"
						tabindex="0"
						@click="onOptionClick(index, $event)"
						@keydown.enter.self.prevent="
							multiMode ? toggleMultiOption(option.id) : pick(index, false)
						"
						@keydown.space.self.prevent="
							multiMode ? toggleMultiOption(option.id) : undefined
						"
					>
						<span
							v-if="multiMode"
							class="opt-check"
							:class="{ checked: isMultiSelected(option.id) }"
							aria-hidden="true"
							>{{ isMultiSelected(option.id) ? '✓' : '' }}</span
						>
						<kbd>{{ index + 1 }}</kbd>
						<span class="label">{{ option.label }}</span>
						<span v-if="option.recommended" class="star">{{
							$t('decisions.card.recommended')
						}}</span>
						<span v-else class="spacer"></span>
						<button
							v-if="!multiMode"
							type="button"
							class="add"
							:disabled="Boolean(pending)"
							:title="$t('decisions.card.addNoteTitle')"
							@click.stop="pick(index, true)"
						>
							{{ $t('decisions.card.addNote') }}
						</button>
					</div>
					<div
						v-if="multiMode && isMultiSelected(option.id)"
						class="multi-note"
					>
						<input
							type="text"
							class="multi-note-input"
							:data-multi-note="option.id"
							:value="multiNotes[option.id] ?? ''"
							:disabled="Boolean(pending)"
							:placeholder="$t('decisions.card.multiNotePlaceholder')"
							@input="
								setMultiNote(
									option.id,
									($event.target as HTMLInputElement).value,
								)
							"
							@keydown="onMultiNoteKey"
						/>
					</div>
					<div v-if="!multiMode && noteFor === option.id" class="note">
						<textarea
							ref="note"
							v-model="note"
							data-input="note"
							:disabled="Boolean(pending)"
							:placeholder="
								$t('decisions.card.notePlaceholder', { label: option.label })
							"
							@keydown="onNoteKey($event, option.id)"
						></textarea>
						<div class="tf">
							<span>{{ $t('decisions.card.noteSend') }}</span>
							<span>{{ $t('decisions.card.noteCancel') }}</span>
						</div>
					</div>
				</div>
				<div v-if="multiMode" class="multi-bar">
					<button
						type="button"
						class="btn pri"
						data-multi-submit
						:disabled="
							multiSelected.length === 0 || submitting || Boolean(pending)
						"
						@click="submitMulti"
					>
						{{ $t('decisions.card.multiSubmit', { n: multiSelected.length }) }}
					</button>
					<span class="multi-hint">{{
						$t('decisions.card.multiSubmitHint')
					}}</span>
				</div>
				<div v-if="viaRunner" class="notice">
					{{ $t('decisions.card.viaRunner') }}
				</div>
				<textarea
					ref="free"
					v-model="freeText"
					class="free"
					rows="1"
					data-input="free"
					:disabled="Boolean(pending)"
					:placeholder="
						card.options.length
							? $t('decisions.card.freeWithOptions')
							: $t('decisions.card.freeOnly')
					"
					@keydown="onFreeKey"
				></textarea>
				<div class="hints">
					<span v-if="hasRecommended"
						><kbd>Enter</kbd> {{ $t('decisions.card.hints.accept') }}</span
					>
					<span v-if="card.options.length"
						><kbd>1</kbd>–<kbd>{{ card.options.length }}</kbd>
						{{ $t('decisions.card.hints.pick') }}</span
					>
					<span
						><kbd>⇧</kbd>+<kbd>1</kbd>… / <kbd>⇧Enter</kbd>
						{{ $t('decisions.card.hints.pickNote') }}</span
					>
					<span><kbd>D</kbd> {{ $t('decisions.card.hints.defer') }}</span>
					<span><kbd>X</kbd> {{ $t('decisions.card.hints.dismiss') }}</span>
					<span><kbd>C</kbd> {{ $t('decisions.card.hints.chat') }}</span>
					<span
						><kbd>↑</kbd><kbd>↓</kbd>
						{{ $t('decisions.card.hints.cards') }}</span
					>
				</div>
			</template>
		</template>
	</section>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { autosizeTextarea } from '@/utils/commentComposer';
	import { defineComponent, type PropType } from 'vue';
	import {
		SPLIT_HINT_MAX_LENGTH,
		STILL_RELEVANT_PROMPT,
		answerChoices,
		answerDetail,
		buildSplitPrompt,
		canCheckCardStatus,
		canSplitCard,
		cardMode,
		deliveryLabel,
		getSplitCardState,
		listenHint,
		listenLabel,
		listenState,
		reopenedNotice,
		setSplitCardState,
		unpickedLabel,
		type CardMode,
		type ListenState,
		type SplitCardState,
	} from '../answer';
	import { decisionsMessage, managerFocusRoom } from '../api';
	import { copyClick, renderWithCopy } from '../copy';
	import {
		isHttpUrl,
		kindLabel,
		linkLabel,
		linkSections,
		messageFullLabel,
		priorityLabel,
		recommendedOption,
		sourceLabel,
		updatedLabel,
	} from '../format';
	import { isSubmitKey } from '../keys';
	import { clickedHttpLink } from '../markdown';
	import type { PendingDecisionPayload, PendingEntry } from '../pendingSend';
	import { reconcileSelection } from '../selection';
	import type { AnswerChoice, CardOption, CardView } from '../types';
	import ActionPanel from './ActionPanel.vue';
	import CopyButton from './CopyButton.vue';

	const PICK_DELAY_MS = 180;
	const FREE_MAX_HEIGHT = 240;

	export default defineComponent({
		name: 'CardPane',
		components: { ActionPanel, CopyButton },
		props: {
			card: { type: Object as PropType<CardView>, required: true },
			position: { type: Number, required: true },
			total: { type: Number, required: true },
			freeDraft: { type: String, default: '' },
			noteDraft: { type: String, default: '' },
			noteForDraft: { type: String, default: '' },
			unsentText: { type: String, default: '' },
			submitting: { type: Boolean, default: false },
			pending: {
				type: Object as PropType<PendingEntry<PendingDecisionPayload> | null>,
				default: null,
			},
		},
		emits: [
			'answer',
			'open-link',
			'update:draft',
			'status-checked',
			'split-requested',
			'undo',
		],
		data() {
			const recommended = recommendedOption(this.card);
			const pendingDraft = this.pending?.payload.draft;
			const pendingChoices = pendingDraft?.choices ?? [];
			const multiMode = pendingChoices.length > 0;
			const multiSelected = pendingChoices.map((c) => c.id);
			const multiNotes: Record<string, string> = {};
			for (const c of pendingChoices) {
				if (c.note) multiNotes[c.id] = c.note;
			}
			const initialSelected =
				pendingDraft?.choice || this.noteForDraft || recommended?.id || null;
			return {
				SPLIT_HINT_MAX_LENGTH,
				chatError: '',
				checkStatusState: 'idle' as 'idle' | 'sending' | 'sent',
				checkStatusError: '',
				splitOpen: false,
				splitHint: '',
				splitError: '',
				FACT_GLYPH: { ok: '✓', bad: '✗', wait: '◷' },
				selected: initialSelected as string | null,
				noteFor: (this.noteForDraft || null) as string | null,
				note: this.noteDraft,
				freeText: this.freeDraft,
				pickTimer: 0 as number,
				selectionCleared: false,
				picked: Boolean(pendingDraft?.choice),
				multiMode,
				multiSelected,
				multiNotes,
			};
		},
		computed: {
			sections() {
				return linkSections(this.card.links);
			},
			mode(): CardMode {
				return cardMode(this.card);
			},
			canMultiSelect(): boolean {
				return this.card.options.length > 1;
			},
			canSubmitMulti(): boolean {
				return (
					this.multiMode &&
					this.multiSelected.length > 0 &&
					!this.submitting &&
					!this.pending &&
					this.mode === 'answer' &&
					!this.card.action
				);
			},
			canCheckStatus(): boolean {
				return canCheckCardStatus(this.card);
			},
			checkStatusLabel(): string {
				if (this.checkStatusState === 'sending') {
					return t('decisions.card.stillRelevantChecking');
				}
				if (this.checkStatusState === 'sent') {
					return t('decisions.card.stillRelevantSent');
				}
				return t('decisions.card.stillRelevant');
			},
			checkStatusTooltip(): string {
				if (this.mode === 'final') {
					return t('decisions.card.stillRelevantClosed');
				}
				if (this.card.session_gone) {
					return t('decisions.card.stillRelevantSessionEnded');
				}
				if (!this.canCheckStatus) {
					return t('decisions.card.stillRelevantUnavailable');
				}
				return t('decisions.card.stillRelevantTitle');
			},
			canSplit(): boolean {
				return canSplitCard(this.card);
			},
			splitState(): SplitCardState {
				return getSplitCardState(this.card.id);
			},
			splitLabel(): string {
				if (this.splitState === 'sending') {
					return t('decisions.card.splitSending');
				}
				if (this.splitState === 'sent') {
					return t('decisions.card.splitSent');
				}
				return t('decisions.card.split');
			},
			splitSendLabel(): string {
				if (this.splitState === 'sending') {
					return t('decisions.card.splitSending');
				}
				return t('decisions.card.splitSend');
			},
			splitTooltip(): string {
				if (this.card.session_gone) {
					return t('decisions.card.splitSessionEnded');
				}
				if (!this.canSplit) {
					return t('decisions.card.splitUnavailable');
				}
				return t('decisions.card.splitTitle');
			},
			delivery(): string | null {
				return deliveryLabel(this.card.delivery);
			},
			listen(): string | null {
				return listenLabel(this.card);
			},
			listenState(): ListenState | null {
				return listenState(this.card);
			},
			listenHint(): string | null {
				return listenHint(this.card);
			},
			priority(): string | null {
				return priorityLabel(this.card);
			},
			unpicked(): string | null {
				return unpickedLabel(this.card);
			},
			reopened(): string | null {
				return reopenedNotice(this.card);
			},
			hasRecommended(): boolean {
				return recommendedOption(this.card) !== null;
			},
			viaRunner(): boolean {
				return (
					this.card.reply_via === 'hook' &&
					Boolean(this.card.source.runner_session)
				);
			},
			contextHtml(): string {
				return renderWithCopy(this.card.context ?? '');
			},
			finalTitle(): string {
				const { state, answer, withdrawn } = this.card;
				if (state === 'closed' && withdrawn) {
					return t('decisions.card.withdrawn', { reason: withdrawn.reason });
				}
				if (state === 'dismissed') return t('decisions.card.dismissed');
				if (state === 'closed') return t('decisions.card.closed');
				if (answer?.deferred) return t('decisions.card.deferred');
				return t('decisions.card.answered');
			},
			finalChoices(): AnswerChoice[] {
				return answerChoices(this.card);
			},
			finalDetail(): string {
				const { state, closed_reason: reason, withdrawn } = this.card;
				if (state === 'closed') return withdrawn ? '' : (reason ?? '');
				return answerDetail(this.card);
			},
		},
		watch: {
			'card.id'() {
				this.chatError = '';
				this.checkStatusState = 'idle';
				this.checkStatusError = '';
				this.splitOpen = false;
				this.splitHint = '';
				this.splitError = '';
				this.multiMode = false;
				this.multiSelected = [];
				this.multiNotes = {};
			},
			canSplit(next: boolean) {
				if (!next) {
					this.splitOpen = false;
				}
			},
			'card.options'(next: CardOption[], previous: CardOption[]) {
				if (this.multiMode) {
					const kept = this.multiSelected.filter((id) => {
						const prevOpt = previous.find((o) => o.id === id);
						const nextOpt = next.find((o) => o.id === id);
						return Boolean(
							prevOpt && nextOpt && prevOpt.label === nextOpt.label,
						);
					});
					if (kept.length !== this.multiSelected.length) {
						this.multiSelected = kept;
						this.selectionCleared = true;
					}
					if (next.length <= 1) {
						this.multiMode = false;
						this.multiSelected = [];
						this.multiNotes = {};
					}
				}
				const result = reconcileSelection(previous, next, {
					selected: this.selected,
					noteFor: this.noteFor,
				});
				if (!result.cleared) {
					if (!this.picked) {
						this.selected = recommendedOption(this.card)?.id ?? this.selected;
					}
					return;
				}
				window.clearTimeout(this.pickTimer);
				this.selected = result.selected;
				if (this.noteFor !== result.noteFor) {
					this.noteFor = result.noteFor;
					this.note = '';
				}
				this.selectionCleared = true;
			},
			freeText(value: string) {
				this.$emit('update:draft', { field: 'free', value });
				void this.$nextTick(() => this.sizeFree());
			},
			noteFor(value: string | null) {
				this.$emit('update:draft', { field: 'noteFor', value: value ?? '' });
			},
			note(value: string) {
				this.$emit('update:draft', { field: 'note', value });
			},
		},
		mounted() {
			this.sizeFree();
		},
		beforeUnmount() {
			window.clearTimeout(this.pickTimer);
		},
		methods: {
			openChat() {
				const session = this.card.source.runner_session;
				if (!session) return;
				this.chatError = '';
				managerFocusRoom(session, {
					cardId: this.card.id,
					createdAtMs: this.card.created_ms,
				}).catch((e) => {
					this.chatError = String(e);
				});
			},
			async checkStatus() {
				if (!this.canCheckStatus || this.checkStatusState !== 'idle') return;
				const cardId = this.card.id;
				this.checkStatusState = 'sending';
				this.checkStatusError = '';
				try {
					await decisionsMessage(cardId, {
						text: STILL_RELEVANT_PROMPT,
						action: 'reply',
					});
					if (this.card.id !== cardId) return;
					this.checkStatusState = 'sent';
					this.$emit('status-checked');
				} catch (error) {
					if (this.card.id !== cardId) return;
					this.checkStatusState = 'idle';
					this.checkStatusError = String(error);
				}
			},
			toggleSplit() {
				if (!this.canSplit || this.splitState !== 'idle') return;
				this.splitOpen = !this.splitOpen;
				if (this.splitOpen) {
					this.splitError = '';
					void this.$nextTick(() => {
						(
							this.$refs.splitHintInput as HTMLInputElement | undefined
						)?.focus();
					});
				}
			},
			closeSplit() {
				if (this.splitState === 'sending') return;
				this.splitOpen = false;
				this.splitHint = '';
				this.splitError = '';
			},
			onSplitHintKey(event: KeyboardEvent) {
				if (event.isComposing || event.keyCode === 229) return;
				if (event.key === 'Escape') {
					event.preventDefault();
					event.stopPropagation();
					this.closeSplit();
					return;
				}
				if (event.key === 'Enter' && !event.shiftKey && !event.altKey) {
					event.preventDefault();
					void this.sendSplit();
				}
			},
			async sendSplit() {
				const cardId = this.card.id;
				if (!this.canSplit || getSplitCardState(cardId) !== 'idle') return;
				const text = buildSplitPrompt(this.card, this.splitHint);
				setSplitCardState(cardId, 'sending');
				this.splitError = '';
				try {
					await decisionsMessage(cardId, {
						text,
						action: 'reply',
					});
					setSplitCardState(cardId, 'sent');
					if (this.card.id !== cardId) return;
					this.splitOpen = false;
					this.splitHint = '';
					this.$emit('split-requested', cardId);
				} catch (error) {
					setSplitCardState(cardId, 'idle');
					if (this.card.id !== cardId) return;
					this.splitError = String(error);
				}
			},
			isMultiSelected(optionId: string): boolean {
				return this.multiSelected.includes(optionId);
			},
			toggleMultiMode() {
				if (!this.canMultiSelect || this.submitting || this.pending) return;
				window.clearTimeout(this.pickTimer);
				this.noteFor = null;
				this.note = '';
				this.multiMode = !this.multiMode;
				if (!this.multiMode) {
					this.multiSelected = [];
					this.multiNotes = {};
				}
			},
			toggleMultiOption(optionId: string) {
				if (
					this.mode !== 'answer' ||
					this.card.action ||
					this.submitting ||
					this.pending
				)
					return;
				this.selectionCleared = false;
				if (this.multiSelected.includes(optionId)) {
					this.multiSelected = this.multiSelected.filter(
						(id) => id !== optionId,
					);
				} else {
					this.multiSelected = [...this.multiSelected, optionId];
				}
			},
			setMultiNote(optionId: string, value: string) {
				this.multiNotes = { ...this.multiNotes, [optionId]: value };
			},
			focusMultiNote(optionId: string) {
				void this.$nextTick(() => {
					const el = (
						this.$el as HTMLElement | undefined
					)?.querySelector<HTMLInputElement>(
						`input[data-multi-note="${CSS.escape(optionId)}"]`,
					);
					el?.focus();
				});
			},
			onMultiNoteKey(event: KeyboardEvent) {
				if (event.key === 'Escape') {
					(event.target as HTMLElement | null)?.blur();
					return;
				}
				if (
					(event.metaKey || event.ctrlKey) &&
					!event.altKey &&
					!event.shiftKey &&
					event.key === 'Enter' &&
					!event.isComposing &&
					event.keyCode !== 229
				) {
					event.preventDefault();
					this.submitMulti();
				}
			},
			submitMulti() {
				if (!this.canSubmitMulti) return;
				const choices: AnswerChoice[] = this.card.options
					.filter((option) => this.multiSelected.includes(option.id))
					.map((option) => {
						const trimmed = (this.multiNotes[option.id] ?? '').trim();
						return trimmed
							? { id: option.id, label: option.label, note: trimmed }
							: { id: option.id, label: option.label };
					});
				if (choices.length === 0) return;
				this.$emit('answer', {
					choices,
					freeText: this.freeText,
				});
			},
			kindLabel,
			sourceLabel,
			linkLabel,
			isHttpUrl,
			messageFullLabel,
			updatedLabel,
			openLink(url: string) {
				this.$emit('open-link', url);
			},
			onContextClick(event: MouseEvent) {
				if (copyClick(event)) return;
				if (copyClick(event)) return;
				const href = clickedHttpLink(event);
				if (href) this.openLink(href);
			},
			acceptRecommended(withNote: boolean) {
				const index = this.card.options.findIndex((o) => o.recommended);
				if (index >= 0) this.pick(index, withNote);
			},
			onOptionClick(index: number, event: MouseEvent) {
				const option = this.card.options[index];
				if (
					!option ||
					this.mode !== 'answer' ||
					this.card.action ||
					this.pending
				)
					return;
				if (
					this.canMultiSelect &&
					(this.multiMode || event.metaKey || event.ctrlKey)
				) {
					if (!this.multiMode) {
						window.clearTimeout(this.pickTimer);
						this.noteFor = null;
						this.note = '';
						this.multiMode = true;
					}
					this.toggleMultiOption(option.id);
					return;
				}
				this.pick(index, event.shiftKey);
			},
			pick(index: number, withNote: boolean) {
				const option = this.card.options[index];
				if (
					!option ||
					this.mode !== 'answer' ||
					this.card.action ||
					this.pending
				)
					return;
				if (this.multiMode && this.canMultiSelect) {
					if (withNote) {
						if (!this.isMultiSelected(option.id)) {
							this.toggleMultiOption(option.id);
						}
						this.focusMultiNote(option.id);
					} else {
						this.toggleMultiOption(option.id);
					}
					return;
				}
				this.selected = option.id;
				this.selectionCleared = false;
				this.picked = true;
				if (withNote) {
					this.noteFor = option.id;
					void this.$nextTick(() => {
						const area = this.$refs.note as HTMLTextAreaElement[] | undefined;
						area?.[0]?.focus();
					});
					return;
				}
				this.noteFor = null;
				this.note = '';
				window.clearTimeout(this.pickTimer);
				this.pickTimer = window.setTimeout(
					() => this.$emit('answer', { choice: option.id }),
					PICK_DELAY_MS,
				);
			},
			focusFree() {
				(this.$refs.free as HTMLTextAreaElement | undefined)?.focus();
			},
			sizeFree() {
				autosizeTextarea(
					this.$refs.free as HTMLTextAreaElement | undefined,
					FREE_MAX_HEIGHT,
				);
			},
			onNoteKey(event: KeyboardEvent, optionId: string) {
				if (this.pending) return;
				if (event.key === 'Escape') {
					this.noteFor = null;
					this.note = '';
					return;
				}
				if (isSubmitKey(event)) {
					event.preventDefault();
					this.$emit('answer', { choice: optionId, note: this.note });
				}
			},
			onFreeKey(event: KeyboardEvent) {
				if (isSubmitKey(event)) {
					if (this.pending) return;
					if (this.multiMode && this.multiSelected.length > 0) {
						event.preventDefault();
						this.submitMulti();
						return;
					}
					if (this.freeText.trim()) {
						event.preventDefault();
						this.$emit('answer', { freeText: this.freeText });
					}
				}
			},
		},
	});
</script>
