<template>
	<div ref="wrap" class="vb-wrap">
		<button
			type="button"
			:class="speaking ? 'btn sm vb-trigger-pill active' : 'ibd vb-icon-btn'"
			:aria-expanded="open ? 'true' : 'false'"
			aria-haspopup="dialog"
			:aria-label="triggerLabel"
			:title="triggerLabel"
			data-act="voice-briefing-toggle"
			@click="toggleOpen"
		>
			<span v-if="speaking" class="vb-speaking-dot" aria-hidden="true"></span>
			<Icon name="wave" />
			<span v-if="speaking" class="vb-speaking-label">{{
				$t('manager.voiceBriefing.reading')
			}}</span>
		</button>

		<div
			v-if="open"
			class="vb-pop"
			role="dialog"
			:aria-label="$t('manager.voiceBriefing.title')"
		>
			<div class="vb-head">
				<div class="vb-head-title">
					<Icon name="wave" />
					<b>{{ $t('manager.voiceBriefing.title') }}</b>
				</div>
				<div class="vb-head-acts">
					<button
						type="button"
						class="ibd vb-mini-btn"
						:disabled="loading"
						:aria-label="$t('manager.voiceBriefing.refresh')"
						:title="$t('manager.voiceBriefing.refresh')"
						data-act="voice-briefing-refresh"
						@click="$emit('refresh')"
					>
						<Icon name="bolt" />
					</button>
					<button
						type="button"
						class="ibd vb-mini-btn"
						:aria-label="$t('manager.voiceBriefing.close')"
						:title="$t('manager.voiceBriefing.close')"
						data-act="voice-briefing-close"
						@click="close"
					>
						<Icon name="x" />
					</button>
				</div>
			</div>

			<div v-if="loading && !briefing" class="vb-loading" role="status">
				{{ $t('manager.voiceBriefing.loading') }}
			</div>

			<template v-else-if="briefing">
				<div v-if="briefing.isEmpty" class="vb-empty" role="status">
					<Icon name="check" />
					<span>{{ $t('manager.voiceBriefing.allClear') }}</span>
				</div>

				<div
					v-else-if="
						!briefing.decisions.length &&
						!briefing.routines.length &&
						!briefing.agentReplies.length
					"
					class="vb-loading"
					role="status"
				>
					<Icon name="alert" />
					<span>{{ $t('manager.voiceBriefing.partialUnavailable') }}</span>
				</div>

				<div v-else class="vb-summary-block">
					<div class="vb-counts" data-test="vb-counts">
						<span>{{ countsSummary }}</span>
						<button
							type="button"
							class="vb-details-toggle"
							:aria-expanded="detailsOpen ? 'true' : 'false'"
							data-act="voice-briefing-details-toggle"
							@click="detailsOpen = !detailsOpen"
						>
							<span>{{
								$t(
									detailsOpen
										? 'manager.voiceBriefing.hidePreview'
										: 'manager.voiceBriefing.showPreview',
								)
							}}</span>
							<Icon :name="detailsOpen ? 'chevronUp' : 'chevronDown'" />
						</button>
					</div>

					<div v-if="detailsOpen" class="vb-preview">
						<div v-if="briefing.decisions.length" class="vb-section">
							<div class="vb-section-label">
								{{ $t('manager.voiceBriefing.decisionsSection') }}
							</div>
							<ul class="vb-list">
								<li
									v-for="(item, idx) in briefing.decisions"
									:key="item.id"
									class="vb-item"
								>
									<span class="vb-item-num">#{{ idx + 1 }}</span>
									<span class="vb-item-text">
										{{ item.title }}
										<em v-if="item.recommendedOption" class="vb-item-meta">
											({{ item.recommendedOption }})
										</em>
									</span>
								</li>
							</ul>
						</div>

						<div v-if="briefing.routines.length" class="vb-section">
							<div class="vb-section-label">
								{{ $t('manager.voiceBriefing.routinesSection') }}
							</div>
							<ul class="vb-list">
								<li
									v-for="item in briefing.routines"
									:key="item.id"
									class="vb-item"
								>
									<span v-if="item.time" class="vb-item-time">{{
										item.time
									}}</span>
									<span class="vb-item-text">{{ item.title }}</span>
								</li>
							</ul>
						</div>

						<div v-if="briefing.agentReplies.length" class="vb-section">
							<div class="vb-section-label">
								{{ $t('manager.voiceBriefing.repliesSection') }}
							</div>
							<ul class="vb-list">
								<li
									v-for="item in briefing.agentReplies"
									:key="item.roomKey"
									class="vb-item"
								>
									<span class="vb-item-text">
										<b>{{ item.title }}</b>
										<span v-if="item.preview" class="vb-item-meta">
											— {{ truncatePreview(item.preview) }}
										</span>
									</span>
								</li>
							</ul>
						</div>
					</div>
				</div>

				<p
					v-if="briefing.partialFailures.length"
					class="vb-partial-note"
					role="status"
				>
					{{ $t('manager.voiceBriefing.partialUnavailable') }}
				</p>

				<div class="vb-actions">
					<button
						type="button"
						class="btn sm pri vb-act-btn"
						:disabled="loading || voiceCallActive"
						:title="
							voiceCallActive
								? $t('manager.voiceBriefing.callAlreadyActive')
								: $t('manager.voiceBriefing.startVoiceCallHint')
						"
						data-act="voice-briefing-call"
						@click="onStartCall"
					>
						<Icon name="phone" />
						<span>{{ $t('manager.voiceBriefing.startVoiceCall') }}</span>
					</button>

					<button
						v-if="speaking"
						type="button"
						class="btn sm vb-act-btn active"
						data-act="voice-briefing-stop"
						@click="$emit('stop-read-aloud')"
					>
						<Icon name="stop" />
						<span>{{ $t('manager.voiceBriefing.stopReading') }}</span>
					</button>
					<button
						v-else
						type="button"
						class="btn sm vb-act-btn"
						:disabled="loading || voiceCallActive || !speakerAvailable"
						:title="readAloudHint"
						data-act="voice-briefing-speak"
						@click="$emit('read-aloud')"
					>
						<Icon name="speak" />
						<span>{{ $t('manager.voiceBriefing.readAloud') }}</span>
					</button>
				</div>
			</template>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { VoiceBriefingResult } from '../voice/voiceBriefing';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'VoiceBriefingButton',
		components: { Icon },
		props: {
			briefing: {
				type: Object as PropType<VoiceBriefingResult | null>,
				default: null,
			},
			loading: { type: Boolean, default: false },
			speaking: { type: Boolean, default: false },
			speakerAvailable: { type: Boolean, default: true },
			voiceCallActive: { type: Boolean, default: false },
		},
		emits: ['open', 'refresh', 'start-call', 'read-aloud', 'stop-read-aloud'],
		data() {
			return {
				open: false,
				detailsOpen: false,
			};
		},
		computed: {
			triggerLabel(): string {
				return this.$t('manager.voiceBriefing.buttonLabel');
			},
			countsSummary(): string {
				if (!this.briefing) return '';
				return this.$t('manager.voiceBriefing.countsSummary', {
					decisions: this.briefing.totalDecisions,
					routines: this.briefing.totalRoutines,
					replies: this.briefing.totalAgentReplies,
				});
			},
			readAloudHint(): string {
				if (this.voiceCallActive) {
					return this.$t('manager.voiceBriefing.callAlreadyActive');
				}
				if (!this.speakerAvailable) {
					return this.$t('manager.voiceBriefing.ttsUnavailable');
				}
				return this.$t('manager.voiceBriefing.readAloudHint');
			},
		},
		mounted() {
			document.addEventListener('pointerdown', this.onDocPointerDown);
			document.addEventListener('keydown', this.onDocKeydown);
		},
		beforeUnmount() {
			document.removeEventListener('pointerdown', this.onDocPointerDown);
			document.removeEventListener('keydown', this.onDocKeydown);
		},
		methods: {
			toggleOpen() {
				this.open = !this.open;
				if (this.open) {
					this.$emit('open');
				}
			},
			close() {
				this.open = false;
			},
			onStartCall() {
				if (this.loading || this.voiceCallActive) return;
				this.open = false;
				this.$emit('start-call');
			},
			onDocPointerDown(e: PointerEvent) {
				if (!this.open) return;
				const wrap = this.$refs.wrap as HTMLElement | undefined;
				if (wrap && e.target instanceof Node && !wrap.contains(e.target)) {
					this.open = false;
				}
			},
			onDocKeydown(e: KeyboardEvent) {
				if (this.open && e.key === 'Escape') {
					this.open = false;
				}
			},
			truncatePreview(text: string): string {
				const clean = text.replace(/\s+/g, ' ').trim();
				return clean.length > 70 ? `${clean.slice(0, 69).trimEnd()}…` : clean;
			},
		},
	});
</script>
