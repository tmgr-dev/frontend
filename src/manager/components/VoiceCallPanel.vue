<template>
	<div
		class="vcall-panel"
		:class="[
			`is-${phase}`,
			`state-${agentState}`,
			{
				'is-muted': muted,
				'is-screen-sharing': screenShareMode !== 'off',
				'is-screen-do': screenShareMode === 'do',
			},
		]"
		role="region"
		:aria-label="$t('manager.voiceCall.panelTitle')"
	>
		<div class="vcall-bar">
			<div class="vcall-left">
				<span class="vcall-dot" aria-hidden="true"></span>
				<b class="vcall-title">{{ $t('manager.voiceCall.panelTitle') }}</b>
				<span class="vcall-state" role="status">{{ stateLabel }}</span>
				<span v-if="phase === 'connected'" class="vcall-timer">{{
					formattedDuration
				}}</span>
				<div
					v-if="phase === 'connected' && !muted"
					class="vcall-meter"
					aria-hidden="true"
				>
					<span
						v-for="(h, idx) in meterBars"
						:key="idx"
						class="vcall-meter-bar"
						:style="{ height: `${h}%` }"
					></span>
				</div>
			</div>

			<div class="vcall-actions">
				<button
					v-if="isLive"
					type="button"
					class="btn sm vcall-btn vcall-screen-btn"
					:class="{ active: screenShareMode !== 'off' }"
					:aria-pressed="screenShareMode !== 'off' ? 'true' : 'false'"
					data-act="vcall-share-screen"
					:title="
						$t(
							screenShareMode !== 'off'
								? 'manager.voiceCall.stopSharing'
								: 'manager.voiceCall.shareScreen',
						)
					"
					@click="$emit('toggle-screen-share')"
				>
					<Icon name="expand" />
					<span>{{
						$t(
							screenShareMode !== 'off'
								? 'manager.voiceCall.stopSharing'
								: 'manager.voiceCall.shareScreen',
						)
					}}</span>
				</button>

				<div
					v-if="isLive && screenShareMode !== 'off'"
					class="vcall-mode-seg"
					role="group"
					:aria-label="$t('manager.voiceCall.shareScreen')"
				>
					<button
						type="button"
						class="vcall-mode-btn"
						:class="{ active: screenShareMode === 'show_me' }"
						:aria-pressed="screenShareMode === 'show_me' ? 'true' : 'false'"
						data-act="vcall-mode-show"
						@click="$emit('set-screen-mode', 'show_me')"
					>
						{{ $t('manager.voiceCall.modeShowMe') }}
					</button>
					<button
						type="button"
						class="vcall-mode-btn is-do"
						:class="{ active: screenShareMode === 'do' }"
						:aria-pressed="screenShareMode === 'do' ? 'true' : 'false'"
						data-act="vcall-mode-do"
						@click="$emit('set-screen-mode', 'do')"
					>
						{{ $t('manager.voiceCall.modeDo') }}
					</button>
					<button
						type="button"
						class="ibd vcall-refresh-btn"
						data-act="vcall-refresh-screen"
						:aria-label="$t('manager.voiceCall.refreshScreen')"
						:title="$t('manager.voiceCall.refreshScreen')"
						@click="$emit('refresh-screen')"
					>
						<Icon name="bolt" />
					</button>
				</div>

				<button
					v-if="isLive"
					type="button"
					class="btn sm vcall-btn"
					:class="{ active: muted }"
					:aria-pressed="muted ? 'true' : 'false'"
					:title="
						$t(muted ? 'manager.voiceCall.unmute' : 'manager.voiceCall.mute')
					"
					@click="$emit('toggle-mute')"
				>
					<Icon :name="muted ? 'micOff' : 'mic'" />
					<span>{{
						$t(muted ? 'manager.voiceCall.unmute' : 'manager.voiceCall.mute')
					}}</span>
				</button>

				<div class="vcall-dev-wrap">
					<button
						type="button"
						class="ibd vcall-dev-btn"
						:class="{ active: devicesOpen }"
						:aria-expanded="devicesOpen ? 'true' : 'false'"
						:aria-label="$t('manager.voiceCall.devices')"
						:title="$t('manager.voiceCall.devices')"
						@click="toggleDevices"
					>
						<Icon name="gear" />
					</button>
					<div v-if="devicesOpen" class="vcall-dev-pop" role="dialog">
						<label class="vcall-dev-field">
							<span>{{ $t('manager.voiceCall.inputDevice') }}</span>
							<select :value="selectedInputId" @change="onInputChange">
								<option value="">
									{{ $t('manager.voiceCall.systemDefault') }}
								</option>
								<option
									v-for="dev in inputDevices"
									:key="dev.deviceId"
									:value="dev.deviceId"
								>
									{{ dev.label }}
								</option>
							</select>
						</label>
						<label class="vcall-dev-field">
							<span>{{ $t('manager.voiceCall.outputDevice') }}</span>
							<select :value="selectedOutputId" @change="onOutputChange">
								<option value="">
									{{ $t('manager.voiceCall.systemDefault') }}
								</option>
								<option
									v-for="dev in outputDevices"
									:key="dev.deviceId"
									:value="dev.deviceId"
								>
									{{ dev.label }}
								</option>
							</select>
						</label>
					</div>
				</div>

				<button
					v-if="isLive"
					type="button"
					class="btn sm vcall-hangup"
					:title="$t('manager.voiceCall.hangup')"
					@click="$emit('hangup')"
				>
					<Icon name="phoneOff" />
					<span>{{ $t('manager.voiceCall.hangup') }}</span>
				</button>
				<button
					v-else-if="error"
					type="button"
					class="ibd"
					:aria-label="$t('manager.voiceCall.dismiss')"
					:title="$t('manager.voiceCall.dismiss')"
					@click="$emit('dismiss-error')"
				>
					<Icon name="x" />
				</button>
			</div>
		</div>

		<div v-if="screenShareMode === 'do'" class="vcall-do-banner" role="status">
			<span class="vcall-do-dot" aria-hidden="true"></span>
			<span>{{ $t('manager.voiceCall.doActiveHint') }}</span>
		</div>

		<p v-if="screenNotice" class="vcall-screen-notice" role="status">
			{{ screenNotice }}
		</p>

		<p v-if="error" class="vcall-error" role="alert">
			{{ error }}
		</p>

		<div v-if="pendingConfirm" class="vcall-confirm" role="alertdialog">
			<div class="vcall-confirm-head">
				<Icon name="shield" />
				<b>{{ $t('manager.voiceCall.confirmTitle') }}</b>
				<span class="vcall-confirm-tool">{{ pendingConfirm.tool }}</span>
			</div>
			<p class="vcall-confirm-body">{{ pendingConfirm.summary }}</p>
			<div class="vcall-confirm-acts">
				<button
					type="button"
					class="btn sm pri"
					data-act="vcall-approve"
					@click="$emit('confirm', true)"
				>
					<Icon name="check" />
					{{ $t('manager.voiceCall.approve') }}
				</button>
				<button
					type="button"
					class="btn sm vcall-deny"
					data-act="vcall-deny"
					@click="$emit('confirm', false)"
				>
					<Icon name="x" />
					{{ $t('manager.voiceCall.deny') }}
				</button>
			</div>
		</div>

		<div v-if="actions.length" class="vcall-cards">
			<div
				v-for="card in actions"
				:key="card.action_id"
				class="vcall-card"
				:class="`status-${card.status}`"
			>
				<span class="vcall-card-pill">{{ card.status }}</span>
				<span class="vcall-card-title">{{ card.title }}</span>
				<span v-if="card.detail" class="vcall-card-detail">{{
					card.detail
				}}</span>
				<button
					v-if="card.ref"
					type="button"
					class="vcall-card-link"
					@click="$emit('open-ref', card.ref)"
				>
					{{ $t('manager.voiceCall.openRef') }}
				</button>
			</div>
		</div>

		<div
			v-if="transcript.length"
			ref="captions"
			class="vcall-captions"
			aria-live="polite"
		>
			<div
				v-for="item in transcript"
				:key="`${item.role}:${item.item_id}`"
				class="vcall-caption"
				:class="[`role-${item.role}`, { 'is-final': item.final }]"
			>
				<span class="vcall-caption-who">{{
					item.role === 'user'
						? $t('manager.messages.you')
						: $t('manager.messages.manager')
				}}</span>
				<span class="vcall-caption-text">{{ item.text }}</span>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type {
		AudioDeviceOption,
		ScreenShareMode,
		VoiceActionCard,
		VoiceActionRef,
		VoiceAgentState,
		VoiceCallPhase,
		VoiceConfirmRequest,
		VoiceTranscriptItem,
	} from '../voice/types';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'VoiceCallPanel',
		components: { Icon },
		props: {
			phase: { type: String as PropType<VoiceCallPhase>, required: true },
			agentState: {
				type: String as PropType<VoiceAgentState>,
				required: true,
			},
			muted: { type: Boolean, default: false },
			inputLevel: { type: Number, default: 0 },
			durationSec: { type: Number, default: 0 },
			error: { type: String, default: '' },
			transcript: {
				type: Array as PropType<VoiceTranscriptItem[]>,
				default: () => [],
			},
			actions: {
				type: Array as PropType<VoiceActionCard[]>,
				default: () => [],
			},
			pendingConfirm: {
				type: Object as PropType<VoiceConfirmRequest | null>,
				default: null,
			},
			inputDevices: {
				type: Array as PropType<AudioDeviceOption[]>,
				default: () => [],
			},
			outputDevices: {
				type: Array as PropType<AudioDeviceOption[]>,
				default: () => [],
			},
			selectedInputId: { type: String, default: '' },
			selectedOutputId: { type: String, default: '' },
			screenShareMode: {
				type: String as PropType<ScreenShareMode>,
				default: 'off',
			},
			screenError: { type: String, default: '' },
		},
		emits: [
			'toggle-mute',
			'toggle-screen-share',
			'set-screen-mode',
			'refresh-screen',
			'hangup',
			'confirm',
			'open-ref',
			'refresh-devices',
			'select-input',
			'select-output',
			'dismiss-error',
		],
		data() {
			return { devicesOpen: false };
		},
		computed: {
			isLive(): boolean {
				return (
					this.phase === 'connecting' ||
					this.phase === 'connected' ||
					this.phase === 'reconnecting' ||
					this.phase === 'ending'
				);
			},
			formattedDuration(): string {
				const m = Math.floor(this.durationSec / 60);
				const s = this.durationSec % 60;
				return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
			},
			stateLabel(): string {
				if (this.phase === 'connecting')
					return this.$t('manager.voiceCall.connecting');
				if (this.phase === 'reconnecting')
					return this.$t('manager.voiceCall.reconnecting');
				if (this.phase === 'ending') return this.$t('manager.voiceCall.ending');
				if (this.phase === 'error')
					return this.$t('manager.voiceCall.errorState');
				if (this.muted) return this.$t('manager.voiceCall.mutedState');
				switch (this.agentState) {
					case 'thinking':
						return this.$t('manager.voiceCall.thinking');
					case 'speaking':
						return this.$t('manager.voiceCall.speaking');
					case 'tool_call':
						return this.$t('manager.voiceCall.toolCall');
					default:
						return this.$t('manager.voiceCall.listening');
				}
			},
			meterBars(): number[] {
				const base = Math.max(0.12, Math.min(1, this.inputLevel));
				return [0.55, 0.9, 1, 0.75].map((w) =>
					Math.max(18, Math.round(base * w * 100)),
				);
			},
			screenNotice(): string {
				if (!this.screenError) return '';
				if (this.screenError === 'excluded_app') {
					return this.$t('manager.voiceCall.screenExcluded');
				}
				if (this.screenError === 'killed') {
					return this.$t('manager.voiceCall.screenKilled');
				}
				return this.screenError;
			},
		},
		watch: {
			transcript: {
				deep: true,
				handler() {
					void this.$nextTick(() => {
						const el = this.$refs.captions as HTMLElement | undefined;
						if (el) el.scrollTop = el.scrollHeight;
					});
				},
			},
		},
		methods: {
			toggleDevices() {
				this.devicesOpen = !this.devicesOpen;
				if (this.devicesOpen) {
					this.$emit('refresh-devices');
				}
			},
			onInputChange(e: Event) {
				const val = (e.target as HTMLSelectElement).value;
				this.$emit('select-input', val);
			},
			onOutputChange(e: Event) {
				const val = (e.target as HTMLSelectElement).value;
				this.$emit('select-output', val);
			},
			openRef(ref: VoiceActionRef) {
				this.$emit('open-ref', ref);
			},
		},
	});
</script>
