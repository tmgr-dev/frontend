<template>
	<div v-if="expanded" class="dec">
		<div class="dh">
			<span class="who">{{ sourceLabel }}</span>
			<span class="age">{{ age }}</span>
		</div>
		<div class="q">{{ question }}</div>
		<div
			v-if="pending"
			class="dec-pending"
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
				class="dec-undo"
				data-undo-btn
				@click="$emit('undo', card.id)"
			>
				{{ $t('decisions.pending.undo') }}
			</button>
		</div>
		<div v-else-if="answerable" class="opts">
			<button
				v-for="option in options"
				:key="option.id"
				type="button"
				data-nav
				:class="{ rec: option.recommended }"
				@click="$emit('answer', option.id)"
			>
				{{ option.label }}
			</button>
		</div>
	</div>
	<button
		v-else
		type="button"
		class="dec"
		data-nav
		@click="$emit('toggle', card.id)"
	>
		<span class="q">{{ question }}</span>
		<span class="chev">›</span>
	</button>
</template>

<script lang="ts">
	import type {
		PendingEntry,
		PendingPopoverPayload,
	} from '@/decisions/pendingSend';
	import type { CardView } from '@/decisions/types';
	import { defineComponent, type PropType } from 'vue';
	import { ageText, isAnswerable, orderOptions } from '../model';

	export default defineComponent({
		emits: ['toggle', 'answer', 'undo'],
		props: {
			card: { type: Object as PropType<CardView>, required: true },
			expanded: { type: Boolean, required: true },
			pending: {
				type: Object as PropType<PendingEntry<PendingPopoverPayload> | null>,
				default: null,
			},
		},
		computed: {
			question(): string {
				return this.card.question || this.card.title;
			},
			sourceLabel(): string {
				const { agent, title } = this.card.source;
				return title ? `${agent} · ${title}` : agent;
			},
			age(): string {
				return ageText(this.card.created_ms, Date.now());
			},
			answerable(): boolean {
				return isAnswerable(this.card);
			},
			options() {
				return orderOptions(this.card.options);
			},
		},
	});
</script>
