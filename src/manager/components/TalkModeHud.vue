<template>
	<div
		class="talk-hud"
		:class="[
			`talk-badge-${badge}`,
			{
				'talk-speaking': speaking && !standby,
				'talk-paused': muted || pausedByTts,
				'talk-standby': standby,
				'talk-overlaid': !!overlayKind,
			},
		]"
		role="region"
		:aria-label="$t('manager.talk.hudTitle')"
	>
		<div class="talk-hud-row">
			<div class="talk-hud-left">
				<span class="talk-hud-label">
					<span class="talk-dot" aria-hidden="true"></span>
					<b>{{ $t('manager.talk.hudTitle') }}</b>
				</span>
				<span class="talk-target" :title="targetLabel">
					&rarr; {{ targetLabel }}
				</span>
				<span :class="['talk-mode-badge', `is-${badge}`]">
					{{ badgeLabel }}
				</span>
				<span v-if="walkActive" class="talk-walk-badge" role="status">
					<span class="talk-walk-dot" aria-hidden="true"></span>
					{{ $t('manager.talkV4.walkBadge') }}
				</span>
			</div>

			<div class="talk-hud-mid">
				<div class="talk-wave" aria-hidden="true">
					<span
						v-for="(bar, idx) in bars"
						:key="idx"
						class="talk-bar"
						:style="{ height: `${Math.max(16, Math.round(bar * 100))}%` }"
					></span>
				</div>
				<span
					v-if="error === 'model-not-installed' || (errorMessage && !active)"
					class="talk-transcript is-hint"
				>
					{{ $t('manager.talk.setupRequired') }}
				</span>
				<span
					v-else-if="standby"
					class="talk-transcript is-hint talk-standby-hint"
					:title="standbyHintText"
				>
					{{ standbyHintText }}
				</span>
				<span
					v-else-if="lastTranscript"
					class="talk-transcript"
					:title="lastTranscript"
				>
					{{ lastTranscript }}
				</span>
				<span v-else class="talk-transcript is-hint">
					{{ $t('manager.talk.listeningHint') }}
				</span>
				<span
					v-if="llmLabel"
					class="talk-llm"
					:class="`is-${llmStatus?.outcome}`"
					:title="llmTitle"
				>
					{{ llmLabel }}
				</span>
			</div>

			<div class="talk-hud-actions">
				<button
					v-if="active && standby"
					type="button"
					class="btn sm pri talk-wake-btn"
					:title="$t('manager.talk.wakeHint')"
					@click="$emit('wake')"
				>
					<Icon name="mic" />
					<span>{{ $t('manager.talk.wake') }}</span>
				</button>
				<button
					v-else-if="active"
					type="button"
					class="btn sm talk-sleep-btn"
					:title="$t('manager.talk.sleepHint')"
					@click="$emit('sleep')"
				>
					<span>{{ $t('manager.talk.sleep') }}</span>
				</button>
				<button
					v-if="active && !standby && !walkActive"
					type="button"
					class="btn sm talk-walk-btn"
					:title="$t('manager.talkV4.walkStartHint')"
					@click="$emit('toggle-walk')"
				>
					<span>{{ $t('manager.talkV4.walkStart') }}</span>
				</button>
				<button
					v-else-if="walkActive"
					type="button"
					class="btn sm talk-walk-btn is-on"
					:title="$t('manager.talkV4.walkStopHint')"
					@click="$emit('toggle-walk')"
				>
					<span>{{ $t('manager.talkV4.walkStop') }}</span>
				</button>
				<button
					v-if="active && !standby"
					type="button"
					class="btn sm talk-mute-btn"
					:class="{ active: muted }"
					:aria-pressed="muted ? 'true' : 'false'"
					:title="$t('manager.talk.muteHint')"
					@click="$emit('toggle-mute')"
				>
					<Icon :name="muted ? 'micOff' : 'mic'" />
					<span>{{
						$t(muted ? 'manager.talk.resume' : 'manager.talk.mute')
					}}</span>
				</button>
				<button
					type="button"
					class="ibd talk-help-btn"
					:class="{ active: helpOpen }"
					:aria-expanded="helpOpen ? 'true' : 'false'"
					:aria-label="$t('manager.talk.commandsHelp')"
					:title="$t('manager.talk.commandsHelp')"
					@click="$emit('toggle-help')"
				>
					<Icon name="help" />
				</button>
				<button
					v-if="active"
					type="button"
					class="btn talk-stop-btn"
					@click="$emit('stop')"
				>
					<Icon name="stop" />
					<span>{{ $t('manager.talk.turnOff') }}</span>
				</button>
				<button
					type="button"
					class="ibd talk-close-btn"
					:aria-label="$t('manager.talk.closeHud')"
					:title="$t('manager.talk.closeHud')"
					@click="$emit('stop')"
				>
					&times;
				</button>
			</div>
		</div>

		<div
			v-if="
				active &&
				!standby &&
				hasDraft &&
				sendMode === 'explicit' &&
				!pendingConfirmStop &&
				autoSendProgress === 0
			"
			class="talk-draft-confirm"
			role="status"
		>
			<span>
				{{ $t('manager.talk.draftConfirmPrompt', { target: targetLabel }) }}
			</span>
			<div class="talk-confirm-actions">
				<button
					type="button"
					class="btn sm pri talk-send-now-btn"
					@click="$emit('send-draft')"
				>
					{{ $t('manager.talk.sendNow') }}
				</button>
				<button
					type="button"
					class="btn sm talk-clear-now-btn"
					@click="$emit('clear-draft')"
				>
					{{ $t('manager.talk.clearNow') }}
				</button>
			</div>
		</div>

		<div
			v-if="overlayKind"
			class="talk-overlay"
			role="alertdialog"
			aria-live="assertive"
			:aria-label="overlayLabel"
			@click.stop.prevent="onOverlayCancel"
			@mousedown.stop.prevent
			@pointerdown.stop
			@touchstart.stop
			@contextmenu.stop.prevent
		>
			<div class="talk-overlay-card">
				<div class="talk-overlay-action">{{ overlayLabel }}</div>
				<div class="talk-overlay-seconds">{{ overlaySeconds }}</div>
				<div class="talk-overlay-bar">
					<i :style="{ width: `${Math.round(overlayProgress * 100)}%` }"></i>
				</div>
				<div class="talk-overlay-hint">
					{{ $t('manager.talk.overlayHint') }}
				</div>
			</div>
		</div>

		<div
			v-if="autoSendProgress > 0 && !overlayKind"
			class="talk-autosend"
			role="status"
		>
			<div class="talk-autosend-bar">
				<i :style="{ width: `${Math.round(autoSendProgress * 100)}%` }"></i>
			</div>
			<span>
				{{
					$t('manager.talk.autoSendCountdown', {
						seconds: (autoSendRemainingMs / 1000).toFixed(1),
					})
				}}
			</span>
			<button
				type="button"
				class="btn sm talk-cancel-btn"
				@click="$emit('cancel-autosend')"
			>
				{{ $t('manager.talk.cancel') }}
			</button>
		</div>

		<div
			v-if="pendingActionKind && pendingActionProgress > 0 && !overlayKind"
			class="talk-pending-action"
			role="status"
		>
			<div class="talk-autosend-bar">
				<i
					:style="{ width: `${Math.round(pendingActionProgress * 100)}%` }"
				></i>
			</div>
			<span>&#9889; {{ pendingActionText }}</span>
			<div class="talk-confirm-actions">
				<button
					type="button"
					class="btn sm talk-pending-cancel-btn"
					@click="$emit('cancel-pending-action')"
				>
					{{ $t('manager.talk.cancelEsc') }}
				</button>
				<button
					type="button"
					class="btn sm pri talk-pending-now-btn"
					@click="$emit('execute-pending-action')"
				>
					{{ $t('manager.talk.executeNow') }}
				</button>
			</div>
		</div>

		<div v-if="pendingConfirmStop" class="talk-confirm" role="alertdialog">
			<span>{{
				$t('manager.talk.confirmStopPrompt', { target: targetLabel })
			}}</span>
			<div class="talk-confirm-actions">
				<button
					type="button"
					class="btn sm talk-confirm-yes"
					@click="$emit('confirm-stop')"
				>
					{{ $t('manager.talk.confirmStopYes') }}
				</button>
				<button type="button" class="btn sm" @click="$emit('cancel-stop')">
					{{ $t('manager.talk.cancel') }}
				</button>
			</div>
		</div>

		<div v-if="rescueText && standby" class="talk-rescue" role="alert">
			<span class="talk-rescue-text">{{
				$t('manager.talkV4.rescueBanner', { text: rescueText })
			}}</span>
			<div class="talk-confirm-actions">
				<button
					type="button"
					class="btn sm talk-rescue-ignore-btn"
					@click="$emit('rescue-ignore')"
				>
					{{ $t('manager.talkV4.rescueIgnore') }}
				</button>
				<button
					type="button"
					class="btn sm pri talk-rescue-wake-btn"
					@click="$emit('rescue-wake')"
				>
					{{ $t('manager.talkV4.rescueWake') }}
				</button>
			</div>
		</div>

		<div v-if="notice" class="talk-notice" role="status">
			{{ $t(`manager.talkV4.${notice}`) }}
		</div>

		<div v-if="errorMessage" class="talk-error" role="alert">
			<span>{{ errorMessage }}</span>
			<button
				v-if="error === 'model-not-installed'"
				type="button"
				class="btn sm"
				@click="$emit('open-voice-settings')"
			>
				{{ $t('manager.talk.openVoiceSettings') }}
			</button>
		</div>

		<div
			v-if="helpOpen"
			class="talk-cheatsheet"
			role="dialog"
			:aria-label="$t('manager.talk.commandsHelp')"
		>
			<div class="talk-cheatsheet-head">
				<b>{{ $t('manager.talk.commandsHelp') }}</b>
				<button type="button" class="btn sm" @click="$emit('toggle-help')">
					&times;
				</button>
			</div>
			<div class="talk-cheatsheet-grid">
				<div>
					<h5>{{ $t('manager.talk.helpScrollTitle') }}</h5>
					<ul>
						<li>{{ $t('manager.talk.helpScrollDown') }}</li>
						<li>{{ $t('manager.talk.helpScrollUp') }}</li>
						<li>{{ $t('manager.talk.helpScrollBottom') }}</li>
						<li>{{ $t('manager.talk.helpScrollTop') }}</li>
						<li>{{ $t('manager.talk.helpExpandClose') }}</li>
					</ul>
				</div>
				<div>
					<h5>{{ $t('manager.talk.helpRoomsTitle') }}</h5>
					<ul>
						<li>{{ $t('manager.talk.helpSwitchRoom') }}</li>
						<li>{{ $t('manager.talk.helpNextPrev') }}</li>
						<li>{{ $t('manager.talk.helpUnreadQuestions') }}</li>
						<li>{{ $t('manager.talk.helpCombo') }}</li>
					</ul>
				</div>
				<div>
					<h5>{{ $t('manager.talk.helpDraftTitle') }}</h5>
					<ul>
						<li>{{ $t('manager.talk.helpSend') }}</li>
						<li>{{ $t('manager.talk.helpReplace') }}</li>
						<li>{{ $t('manager.talk.helpClearUndo') }}</li>
						<li>{{ $t('manager.talk.helpCancel') }}</li>
						<li>{{ $t('manager.talkV4.helpEdit') }}</li>
						<li>{{ $t('manager.talkV4.helpCopy') }}</li>
						<li>{{ $t('manager.talkV4.helpNumbers') }}</li>
						<li>{{ $t('manager.talkV4.helpRoutine') }}</li>
					</ul>
				</div>
				<div>
					<h5>{{ $t('manager.talk.helpSessionTitle') }}</h5>
					<ul>
						<li>{{ $t('manager.talk.helpSleepWake') }}</li>
						<li>{{ $t('manager.talk.helpReadStop') }}</li>
						<li>{{ $t('manager.talk.helpQuestions') }}</li>
						<li>{{ $t('manager.talk.helpArtifactsStop') }}</li>
					</ul>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { appLabel } from '../openInApp';
	import { parseCustomPhrases } from '../stt/commandRouter';
	import type { TalkBadge } from '../stt/talkMode';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'ManagerTalkModeHud',
		components: { Icon },
		props: {
			active: { type: Boolean, default: false },
			muted: { type: Boolean, default: false },
			standby: { type: Boolean, default: false },
			wakePhrases: { type: String, default: '' },
			pausedByTts: { type: Boolean, default: false },
			speaking: { type: Boolean, default: false },
			badge: { type: String as PropType<TalkBadge>, default: 'listening' },
			targetLabel: { type: String, default: '' },
			bars: { type: Array as PropType<number[]>, default: () => [] },
			lastTranscript: { type: String, default: '' },
			hasDraft: { type: Boolean, default: false },
			sendMode: { type: String, default: 'explicit' },
			autoSendProgress: { type: Number, default: 0 },
			autoSendRemainingMs: { type: Number, default: 0 },
			pendingActionKind: {
				type: String as PropType<string | null>,
				default: null,
			},
			pendingActionTarget: { type: String, default: '' },
			pendingActionProgress: { type: Number, default: 0 },
			pendingActionRemainingMs: { type: Number, default: 0 },
			pendingConfirmStop: { type: Boolean, default: false },
			helpOpen: { type: Boolean, default: false },
			error: { type: String as PropType<string | null>, default: null },
			notice: { type: String, default: '' },
			rescueText: { type: String, default: '' },
			walkActive: { type: Boolean, default: false },
			compact: { type: Boolean, default: false },
			llmStatus: {
				type: Object as PropType<{
					kind: 'resolve' | 'polish' | 'plan';
					outcome: 'ok' | 'timeout' | 'error';
					ms: number;
					detail?: string;
				} | null>,
				default: null,
			},
		},
		emits: [
			'stop',
			'toggle-mute',
			'toggle-walk',
			'sleep',
			'wake',
			'toggle-help',
			'cancel-autosend',
			'cancel-pending-action',
			'rescue-wake',
			'rescue-ignore',
			'execute-pending-action',
			'send-draft',
			'clear-draft',
			'confirm-stop',
			'cancel-stop',
			'open-voice-settings',
		],
		data() {
			return { keyListening: false };
		},
		watch: {
			overlayKind: {
				immediate: true,
				handler(kind: string | null) {
					if (kind && !this.keyListening) {
						window.addEventListener('keydown', this.onOverlayKey, true);
						this.keyListening = true;
					} else if (!kind && this.keyListening) {
						this.stopKeyListening();
					}
				},
			},
		},
		beforeUnmount() {
			this.stopKeyListening();
		},
		methods: {
			stopKeyListening() {
				window.removeEventListener('keydown', this.onOverlayKey, true);
				this.keyListening = false;
			},
			onOverlayCancel() {
				this.$emit(
					this.overlayKind === 'autosend'
						? 'cancel-autosend'
						: 'cancel-pending-action',
				);
			},
			onOverlayKey(e: KeyboardEvent) {
				if (!this.overlayKind || e.repeat || e.isComposing) return;
				const plain = !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey;
				const target = e.target as HTMLElement | null;
				const editable = Boolean(
					target?.closest?.('input, textarea, select, [contenteditable]'),
				);
				const confirm =
					plain && (e.key === 'Enter' || (e.code === 'Space' && !editable));
				if (e.code === 'Space' && !confirm) return;
				if (e.key !== 'Escape' && !confirm) return;
				e.preventDefault();
				e.stopImmediatePropagation();
				if (!confirm) {
					this.onOverlayCancel();
				} else {
					this.$emit(
						this.overlayKind === 'autosend'
							? 'send-draft'
							: 'execute-pending-action',
					);
				}
			},
		},
		computed: {
			llmTitle(): string {
				const s = this.llmStatus;
				if (!s) return '';
				const kind = this.$t(`manager.talk.llmKind.${s.kind}`) as string;
				return s.detail ? `${kind}\n${s.detail}` : kind;
			},
			llmLabel(): string {
				const s = this.llmStatus;
				if (!s) return '';
				if (s.outcome === 'ok') {
					return this.$t('manager.talk.llmOk', { ms: Math.round(s.ms) });
				}
				return this.$t(
					s.outcome === 'timeout'
						? 'manager.talk.llmTimeout'
						: 'manager.talk.llmError',
				);
			},
			overlayKind(): 'pending' | 'autosend' | null {
				if (this.compact) return null;
				if (this.pendingActionKind && this.pendingActionProgress > 0) {
					return 'pending';
				}
				if (this.autoSendProgress > 0) return 'autosend';
				return null;
			},
			overlayLabel(): string {
				if (this.overlayKind === 'autosend') {
					return this.$t('manager.talk.overlayAutoSend', {
						target: this.targetLabel,
					});
				}
				return this.pendingActionLabel;
			},
			overlaySeconds(): number {
				const ms =
					this.overlayKind === 'autosend'
						? this.autoSendRemainingMs
						: this.pendingActionRemainingMs;
				return Math.max(1, Math.ceil(ms / 1000));
			},
			overlayProgress(): number {
				return this.overlayKind === 'autosend'
					? this.autoSendProgress
					: this.pendingActionProgress;
			},
			badgeLabel(): string {
				const map: Record<TalkBadge, string> = {
					idle: 'manager.talk.badgeIdle',
					listening: 'manager.talk.badgeListening',
					standby: 'manager.talk.badgeStandby',
					unfocused: 'manager.talk.badgeUnfocused',
					dictation: 'manager.talk.badgeDictation',
					command: 'manager.talk.badgeCommand',
					transcribing: 'manager.talk.badgeTranscribing',
					sent: 'manager.talk.badgeSent',
					'paused-tts': 'manager.talk.badgePausedTts',
					muted: 'manager.talk.badgeMuted',
					'confirm-stop': 'manager.talk.badgeConfirmStop',
				};
				return this.$t(map[this.badge] ?? 'manager.talk.badgeListening');
			},
			standbyHintText(): string {
				const custom = parseCustomPhrases(this.wakePhrases);
				if (custom.length > 0) {
					return this.$t('manager.talk.standbyHintCustom', {
						phrase: custom.slice(0, 2).join(' / '),
					});
				}
				return this.$t('manager.talk.standbyHint');
			},
			pendingActionLabel(): string {
				const actionMap: Record<string, string> = {
					send: this.$t('manager.talk.pendingActionSend'),
					'clear-draft': this.$t('manager.talk.pendingActionClearDraft'),
					'delete-last-paragraph': this.$t(
						'manager.talk.pendingActionDeleteParagraph',
					),
					'switch-room': this.$t('manager.talk.pendingActionSwitchRoom', {
						target: this.pendingActionTarget,
					}),
					'open-artifacts': this.$t('manager.talk.pendingActionOpenArtifacts'),
					'create-routine': this.$t('manager.talkV4.pendingCreateRoutine', {
						target: this.pendingActionTarget,
					}),
					'open-in-app': this.$t('manager.talkV4.pendingOpenInApp', {
						target: this.pendingActionTarget,
					}),
				};
				return (
					actionMap[this.pendingActionKind ?? ''] ??
					this.pendingActionKind ??
					''
				);
			},
			pendingActionText(): string {
				const seconds = Math.max(
					1,
					Math.ceil(this.pendingActionRemainingMs / 1000),
				);
				return this.$t('manager.talk.pendingActionCountdown', {
					action: this.pendingActionLabel,
					seconds,
				});
			},
			errorMessage(): string {
				if (!this.error) return '';
				if (this.error === 'model-not-installed') {
					return this.$t('manager.talk.modelNotInstalled');
				}
				if (this.error.startsWith('ambiguous-room:')) {
					return this.$t('manager.talk.ambiguousRoom', {
						query: this.error.slice('ambiguous-room:'.length),
					});
				}
				if (this.error.startsWith('room-not-found:')) {
					return this.$t('manager.talk.roomNotFound', {
						query: this.error.slice('room-not-found:'.length),
					});
				}
				if (this.error.startsWith('replace-not-found:')) {
					return this.$t('manager.talk.replaceNotFound', {
						phrase: this.error.slice('replace-not-found:'.length),
					});
				}
				if (this.error.startsWith('word-not-found:')) {
					return this.$t('manager.talkV4.wordNotFound', {
						word: this.error.slice('word-not-found:'.length),
					});
				}
				if (this.error.startsWith('reply-not-found:')) {
					return this.$t('manager.talkV4.replyNotFound', {
						query: this.error.slice('reply-not-found:'.length),
					});
				}
				if (this.error === 'no-code-block') {
					return this.$t('manager.talkV4.noCodeBlock');
				}
				if (this.error === 'nothing-to-copy') {
					return this.$t('manager.talkV4.nothingToCopy');
				}
				if (this.error === 'nothing-numbered') {
					return this.$t('manager.talkV4.nothingNumbered');
				}
				if (this.error.startsWith('number-not-found:')) {
					return this.$t('manager.talkV4.numberNotFound', {
						n: this.error.slice('number-not-found:'.length),
					});
				}
				if (this.error === 'routine-failed') {
					return this.$t('manager.talkV4.routineFailed');
				}
				if (this.error === 'copy-failed') {
					return this.$t('manager.talkV4.copyFailed');
				}
				if (this.error === 'no-link') {
					return this.$t('manager.talkV4.noLink');
				}
				if (this.error === 'no-path') {
					return this.$t('manager.talkV4.noPath');
				}
				if (this.error === 'remote-path') {
					return this.$t('manager.talkV4.remotePath');
				}
				if (this.error === 'open-unavailable') {
					return this.$t('manager.talkV4.openUnavailable');
				}
				if (this.error.startsWith('app-not-found:')) {
					return this.$t('manager.talkV4.appNotFound', {
						app: appLabel(this.error.slice('app-not-found:'.length)),
					});
				}
				if (this.error === 'open-failed') {
					return this.$t('manager.talkV4.openFailed');
				}
				return this.error;
			},
		},
	});
</script>
