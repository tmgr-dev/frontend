<template>
	<section
		ref="panel"
		class="qpocket"
		role="dialog"
		tabindex="-1"
		:aria-label="
			$t('manager.questionsPocket.title', { count: questions.length })
		"
		@keydown.esc.stop.prevent="$emit('close')"
	>
		<header class="qpocket-head">
			<span class="qpocket-title">
				{{ $t('manager.questionsPocket.title', { count: questions.length }) }}
			</span>
			<span v-if="!dismissAllowed" class="qpocket-note">
				{{ $t('manager.questionsPocket.remoteNote') }}
			</span>
			<div class="qpocket-head-actions">
				<button
					type="button"
					class="btn sm"
					:disabled="busy || !dismissAllowed || !questions.length"
					:title="
						!dismissAllowed
							? $t('manager.questionsPocket.remoteNote')
							: undefined
					"
					@click="$emit('drop-all')"
				>
					{{ $t('manager.questionsPocket.dropAll') }}
				</button>
				<button
					type="button"
					class="qpocket-close"
					:aria-label="$t('manager.questionsPocket.close')"
					:title="$t('manager.questionsPocket.close')"
					@click="$emit('close')"
				>
					&times;
				</button>
			</div>
		</header>
		<ul class="qpocket-list">
			<li v-for="q in questions" :key="q.id" class="qpocket-item">
				<div class="qpocket-body">
					<p class="qpocket-text">{{ q.text }}</p>
					<p v-if="q.context" class="qpocket-ctx">{{ q.context }}</p>
					<span class="qpocket-age">{{ ageLabel(q.asked_s) }}</span>
				</div>
				<div class="qpocket-actions">
					<button type="button" class="btn pri sm" @click="$emit('answer', q)">
						{{ $t('manager.questionsPocket.answer') }}
					</button>
					<button
						type="button"
						class="btn sm"
						:disabled="busy || !dismissAllowed"
						:title="
							!dismissAllowed
								? $t('manager.questionsPocket.remoteNote')
								: undefined
						"
						@click="$emit('dismiss', q.id)"
					>
						{{ $t('manager.questionsPocket.dismiss') }}
					</button>
				</div>
			</li>
		</ul>
	</section>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { OpenQuestion } from '../types';

	export default defineComponent({
		name: 'ManagerQuestionsPocketPopover',
		props: {
			questions: {
				type: Array as PropType<OpenQuestion[]>,
				required: true,
			},
			local: { type: Boolean, default: false },
			canDismiss: {
				type: Boolean as PropType<boolean | undefined>,
				default: undefined,
			},
			busy: { type: Boolean, default: false },
			nowSeconds: { type: Number, default: 0 },
		},
		emits: ['answer', 'dismiss', 'drop-all', 'close'],
		computed: {
			dismissAllowed(): boolean {
				return this.canDismiss ?? this.local;
			},
		},
		mounted() {
			(this.$refs.panel as HTMLElement | undefined)?.focus?.();
		},
		methods: {
			ageLabel(askedS: number): string {
				const now = this.nowSeconds || Math.floor(Date.now() / 1000);
				const secs = Math.max(0, now - askedS);
				if (secs < 60) return this.$t('manager.questionsPocket.ageNow');
				if (secs < 3600) {
					return this.$t('manager.questionsPocket.ageMin', {
						count: Math.floor(secs / 60),
					});
				}
				if (secs < 86400) {
					return this.$t('manager.questionsPocket.ageHour', {
						count: Math.floor(secs / 3600),
					});
				}
				return this.$t('manager.questionsPocket.ageDay', {
					count: Math.floor(secs / 86400),
				});
			},
		},
	});
</script>
