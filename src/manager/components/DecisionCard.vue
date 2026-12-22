<template>
	<div
		:class="['dcard', { perm: isPermission, done: mode === 'final' }]"
		:data-card="cardId"
	>
		<p v-if="!state.card && !state.error" class="dc-note">
			{{ $t('manager.decision.loading') }}
		</p>
		<template v-if="state.card">
			<div class="dc-title">
				<Icon
					v-if="isPermission"
					:name="mode === 'final' ? 'check' : 'shield'"
				/>{{ state.card.title }}
			</div>
			<div v-if="state.card.question" class="dc-q">
				{{ state.card.question }}
			</div>
			<button
				v-if="mode !== 'final'"
				type="button"
				class="dc-open"
				data-open-in-decisions
				@click="openInDecisions"
			>
				{{ $t('manager.decision.openCard') }}
			</button>
			<div v-if="mode === 'final'" class="dc-note dc-final">
				{{ finalText }}
			</div>
			<p v-else-if="mode === 'action'" class="dc-note">
				{{ $t('manager.decision.openInDecisions') }}
			</p>
			<template v-else>
				<div
					v-if="pending"
					class="dc-pending"
					data-pending-bar
					role="status"
					aria-live="polite"
				>
					<span>{{
						$t('decisions.pending.sendingIn', {
							seconds: pending.remainingSeconds,
						})
					}}</span>
					<button
						type="button"
						class="dc-undo"
						data-undo-btn
						@click="undoPending"
					>
						{{ $t('decisions.pending.undo') }}
					</button>
				</div>
				<div class="dc-opts">
					<button
						v-for="option in state.card.options"
						:key="option.id"
						type="button"
						:class="['dc-opt', { rec: option.recommended }]"
						:disabled="state.busy || Boolean(pending)"
						@click="pick(option.id)"
					>
						{{ option.label }}
					</button>
				</div>
				<form class="dc-free" @submit.prevent="sendFree">
					<input
						v-model="free"
						type="text"
						:placeholder="$t('manager.decision.freePlaceholder')"
						:disabled="state.busy || Boolean(pending)"
					/>
					<button
						type="submit"
						:disabled="state.busy || Boolean(pending) || !free.trim()"
					>
						{{ $t('manager.decision.send') }}
					</button>
				</form>
			</template>
		</template>
		<p v-if="state.error" class="dc-note dc-err" role="alert">
			{{ state.error }}
		</p>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { defineComponent } from 'vue';
	import { answerSummary } from '../../decisions/answer';
	import {
		decisionsAnswer,
		decisionsGet,
		onDecisionsChanged,
	} from '../../decisions/api';
	import {
		managerDecisionsPendingSend,
		type PendingEntry,
		type PendingManagerPayload,
	} from '../../decisions/pendingSend';
	import type { Answer } from '../../decisions/types';
	import { decisionsFocusCard } from '../api';
	import {
		answerState,
		choiceAnswer,
		createDecisionCardLoader,
		freeTextAnswer,
	} from '../decisionCard';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'ManagerDecisionCard',
		components: { Icon },
		props: { cardId: { type: String, required: true } },
		setup(props) {
			return createDecisionCardLoader(
				{ get: decisionsGet, answer: decisionsAnswer },
				props.cardId,
			);
		},
		data() {
			const existing = managerDecisionsPendingSend.get(this.cardId);
			return {
				free: existing?.payload.freeText ?? '',
				unlisten: null as null | (() => void),
				gone: false,
			};
		},
		computed: {
			pending(): PendingEntry<PendingManagerPayload> | null {
				return managerDecisionsPendingSend.get(this.cardId);
			},
			isPermission(): boolean {
				return this.state.card?.kind === 'permission';
			},
			mode() {
				return this.state.card ? answerState(this.state.card) : 'answer';
			},
			finalText(): string {
				const card = this.state.card;
				if (!card) return '';
				return card.answer
					? answerSummary(card, card.answer)
					: t('decisions.card.closed');
			},
		},
		watch: {
			mode(next: string) {
				if (next === 'final') {
					managerDecisionsPendingSend.cancel(this.cardId);
				}
			},
		},
		mounted() {
			void this.load();
			void onDecisionsChanged(() => void this.load())
				.then((off) => {
					if (this.gone) off();
					else this.unlisten = off;
				})
				.catch(() => undefined);
		},
		beforeUnmount() {
			this.gone = true;
			this.unlisten?.();
		},
		methods: {
			openInDecisions() {
				decisionsFocusCard(this.cardId).catch((e) => {
					this.state.error = String(e);
				});
			},
			pick(id: string) {
				if (!this.state.card || this.state.busy || this.pending) return;
				const answer = choiceAnswer(this.state.card, id);
				this.scheduleAnswer(answer);
			},
			sendFree() {
				if (this.state.busy || this.pending) return;
				const answer = this.state.card
					? freeTextAnswer(this.state.card, this.free)
					: null;
				if (!answer) return;
				this.scheduleAnswer(answer, this.free);
			},
			scheduleAnswer(answer: Answer, freeText?: string) {
				managerDecisionsPendingSend.schedule(
					this.cardId,
					{ answer, freeText },
					async (payload) => {
						await this.submit(payload.answer);
						if (!this.state.error && payload.freeText !== undefined) {
							this.free = '';
						}
					},
				);
			},
			undoPending() {
				managerDecisionsPendingSend.cancel(this.cardId);
			},
		},
	});
</script>
