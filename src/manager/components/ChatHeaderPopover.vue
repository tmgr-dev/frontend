<template>
	<div class="mh2-more" @keydown.esc.stop="close">
		<button
			v-if="!hideTrigger"
			ref="trigger"
			type="button"
			class="ibd mh2-more-btn"
			:class="{ active: isOpen }"
			aria-haspopup="dialog"
			:aria-expanded="isOpen ? 'true' : 'false'"
			:aria-label="$t('manager.header.moreActions')"
			:title="$t('manager.header.moreActions')"
			data-act="more-actions"
			@click="toggle"
		>
			<Icon name="more" />
			<span
				v-if="attentionCount > 0"
				class="mh2-more-badge"
				data-attention-badge
				>{{ attentionCount > 99 ? '99+' : attentionCount }}</span
			>
			<span
				v-else-if="artifactCount > 0"
				class="mh2-more-dot"
				data-artifact-dot
				aria-hidden="true"
			></span>
		</button>

		<Teleport to="body" :disabled="!hideTrigger">
			<div
				v-if="isOpen"
				:class="hideTrigger ? 'manager mgr-pop-portal' : 'mh2-pop-wrap'"
			>
				<div
					ref="popover"
					:class="['mh2-popover', { 'mh2-popover-fixed': hideTrigger }]"
					:style="hideTrigger ? fixedStyle : undefined"
					role="dialog"
					:aria-label="$t('manager.header.moreActions')"
					@keydown.esc.stop="close"
				>
					<div class="mh2-pop-head">
						<div class="mh2-pop-title-row">
							<b class="mh2-pop-title">{{ title }}</b>
							<button
								v-if="info.room.session"
								type="button"
								class="mh2-pop-copy"
								:title="$t('manager.header.copySessionId')"
								:aria-label="$t('manager.header.copySessionId')"
								data-act="copy-session-id"
								@click="act('copy-session-id')"
							>
								<Icon name="copy" />
							</button>
						</div>
						<div v-if="metaLine" class="mh2-pop-meta">{{ metaLine }}</div>
						<div v-if="hasContext" :class="['mh2-pop-ctx', ctxLevel]">
							<div class="mh2-pop-ctx-row">
								<span>{{ $t('manager.header.context') }}</span>
								<em>{{ ctxText }}</em>
							</div>
							<span class="mh2-pop-ctx-bar"
								><i :style="{ width: `${ctxPctClamped}%` }"></i
							></span>
						</div>
						<div
							v-if="quota"
							:class="['mh2-pop-ctx', 'mh2-pop-lim', quota.level]"
							:title="quotaTooltip"
							data-provider-limits
						>
							<div class="mh2-pop-ctx-row">
								<span>{{ $t('manager.header.limits') }}</span>
								<em>{{ quotaText }}</em>
							</div>
							<span class="mh2-pop-ctx-bar"
								><i :style="{ width: `${quota.lowestRemainingPct}%` }"></i
							></span>
							<div v-if="quotaResetText" class="mh2-pop-lim-reset">
								{{ quotaResetText }}
							</div>
						</div>
					</div>

					<div class="mh2-pop-sec">
						<span class="mh2-pop-sec-h">{{
							$t('manager.header.quickActions')
						}}</span>
						<div class="mh2-pop-grid">
							<button
								v-if="canOpenInWindow"
								type="button"
								class="mh2-pop-tile"
								data-act="open-in-window"
								@click="act('open-in-window')"
							>
								<Icon name="popout" />
								<span>{{ $t('manager.header.openInWindow') }}</span>
							</button>
							<button
								v-if="canSwitch"
								type="button"
								class="mh2-pop-tile"
								:disabled="busy"
								data-act="switch"
								@click="act('switch')"
							>
								<Icon name="swap" />
								<span>{{ $t('manager.header.switchAgent') }}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile"
								:class="{ hasbadge: openDecisions > 0 }"
								data-decisions-badge
								data-act="open-decisions"
								:title="
									openDecisions > 0
										? $t('manager.decision.openCount', openDecisions)
										: $t('manager.header.decisions')
								"
								@click="act('open-decisions')"
							>
								<Icon name="shield" />
								<span>{{ $t('manager.header.decisions') }}</span>
								<span v-if="openDecisions > 0" class="mh2-tile-badge">{{
									openDecisions
								}}</span>
							</button>
							<button
								v-if="questionCount > 0"
								type="button"
								class="mh2-pop-tile hasbadge qpocket-trigger"
								:class="{ active: questionsOpen }"
								data-act="toggle-questions"
								:aria-label="
									$t('manager.questionsPocket.badgeLabel', {
										count: questionCount,
									})
								"
								@click="act('toggle-questions')"
							>
								<Icon name="help" />
								<span>{{ $t('manager.header.questions') }}</span>
								<span class="mh2-tile-badge">?{{ questionCount }}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile"
								:class="{ hasbadge: artifactCount > 0 }"
								data-act="open-artifacts"
								@click="act('open-artifacts')"
							>
								<Icon name="file" />
								<span>{{ $t('manager.header.artifacts') }}</span>
								<span v-if="artifactCount > 0" class="mh2-tile-badge">{{
									artifactCount
								}}</span>
							</button>
							<button
								v-if="canOpenFiles"
								type="button"
								class="mh2-pop-tile"
								data-act="open-files"
								@click="act('open-files')"
							>
								<Icon name="folder" />
								<span>{{ $t('manager.header.files') }}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile"
								:aria-label="$t('manager.header.search')"
								:title="$t('manager.header.search')"
								data-act="search"
								@click="act('search')"
							>
								<Icon name="search" />
								<span>{{ $t('manager.header.search') }}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile"
								:class="{ active: talkActive }"
								:aria-pressed="talkActive ? 'true' : 'false'"
								:title="
									$t(
										talkActive ? 'manager.talk.turnOff' : 'manager.talk.turnOn',
									)
								"
								data-act="toggle-talk"
								@click="act('toggle-talk')"
							>
								<Icon name="mic" />
								<span>{{
									$t(
										talkActive
											? 'manager.header.voiceDictationOn'
											: 'manager.header.voiceDictation',
									)
								}}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile talk-ptt-btn"
								:class="{ active: pttActive }"
								:aria-pressed="pttActive ? 'true' : 'false'"
								:aria-label="
									$t('manager.header.pushToTalk', { hotkey: pttHotkey })
								"
								:title="$t('manager.header.pushToTalk', { hotkey: pttHotkey })"
								data-act="ptt"
								@pointerdown.prevent="onPttStart"
								@pointerup="onPttEnd"
								@pointercancel="onPttEnd"
								@pointerleave="onPttEnd"
							>
								<Icon name="wave" />
								<span>{{ pttHotkey }}</span>
							</button>
							<button
								v-if="canPin"
								type="button"
								class="mh2-pop-tile"
								:class="{ active: pinned }"
								:aria-pressed="pinned ? 'true' : 'false'"
								data-act="toggle-pin"
								@click="act('toggle-pin')"
							>
								<Icon name="pin" />
								<span>{{
									$t(pinned ? 'manager.header.unpin' : 'manager.header.pin')
								}}</span>
							</button>
							<button
								v-if="canRename"
								type="button"
								class="mh2-pop-tile"
								:disabled="busy"
								data-act="rename"
								@click="act('rename-start')"
							>
								<Icon name="edit" />
								<span>{{ $t('manager.header.rename') }}</span>
							</button>
							<button
								type="button"
								class="mh2-pop-tile"
								:class="{ active: manulVisible }"
								:aria-pressed="manulVisible ? 'true' : 'false'"
								data-act="toggle-manul"
								@click="act('toggle-manul')"
							>
								<Icon name="manul" />
								<span>{{
									$t(
										manulVisible
											? 'manager.header.manulMascotOn'
											: 'manager.header.manulMascot',
									)
								}}</span>
							</button>
						</div>
					</div>

					<div v-if="hasSessionControls" class="mh2-pop-sec mh2-pop-controls">
						<span class="mh2-pop-sec-h">{{
							$t('manager.header.sessionControls')
						}}</span>
						<div class="mh2-pop-ctl-list">
							<button
								v-if="canStartManager"
								type="button"
								class="mh2-pop-ctl pri"
								data-act="start-manager"
								:disabled="managerStartBusy"
								@click="act('start-manager')"
							>
								<Icon name="play" />
								<span>{{
									managerStartBusy
										? $t('manager.startManager.starting')
										: $t('manager.startManager.startButton')
								}}</span>
							</button>
							<button
								v-else-if="canRestartManager"
								type="button"
								class="mh2-pop-ctl"
								data-act="restart-manager"
								:disabled="managerStartBusy"
								@click="act('restart-manager')"
							>
								<Icon name="refresh" />
								<span>{{
									managerStartBusy
										? $t('manager.startManager.restarting')
										: $t('manager.startManager.restartButton')
								}}</span>
							</button>
							<button
								v-if="canInterrupt"
								type="button"
								class="mh2-pop-ctl"
								data-act="interrupt"
								:disabled="busy"
								:title="$t('manager.header.interruptHint')"
								@click="act('interrupt')"
							>
								<Icon name="pause" />
								<span>{{ $t('manager.header.interrupt') }}</span>
							</button>
							<button
								v-if="canResume"
								type="button"
								class="mh2-pop-ctl"
								data-act="resume"
								:disabled="busy"
								:title="$t('manager.header.resumeHint')"
								@click="act('resume')"
							>
								<Icon name="play" />
								<span>{{ $t('manager.header.resume') }}</span>
							</button>
							<button
								v-if="canRestart"
								type="button"
								class="mh2-pop-ctl"
								data-act="restart"
								:disabled="busy"
								@click="act('restart')"
							>
								<Icon name="refresh" />
								<span>{{ $t('manager.header.restart') }}</span>
							</button>
							<button
								v-if="canFork"
								type="button"
								class="mh2-pop-ctl"
								data-act="fork"
								:disabled="busy"
								@click="act('fork')"
							>
								<Icon name="fork" />
								<span>{{ $t('manager.header.fork') }}</span>
							</button>
							<button
								v-if="canStop && !exited"
								type="button"
								class="mh2-pop-ctl danger"
								data-act="stop"
								:disabled="busy"
								@click="act('stop')"
							>
								<Icon name="stop" />
								<span>{{ $t('manager.header.stop') }}</span>
							</button>
							<button
								v-if="canStop && !exited"
								type="button"
								class="mh2-pop-ctl danger"
								data-act="force"
								:disabled="busy"
								@click="act('force')"
							>
								<Icon name="x" />
								<span>{{ $t('manager.header.forceStop') }}</span>
							</button>
							<button
								v-else-if="canDelete && exited"
								type="button"
								class="mh2-pop-ctl danger"
								data-act="delete"
								:disabled="busy"
								@click="act('delete')"
							>
								<Icon name="trash" />
								<span>{{ $t('manager.header.delete') }}</span>
							</button>
						</div>
					</div>
				</div>
			</div>
		</Teleport>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { RoomInfo } from '../types';
	import {
		formatQuotaResetLine,
		formatQuotaSummaryText,
		formatQuotaTooltip,
		type ProviderQuotaSummary,
	} from '../providerLimits';
	import Icon from './Icon.vue';
	import {
		contextFull,
		contextLevel,
		type RoomMenuAction,
	} from './viewHelpers';

	export default defineComponent({
		name: 'ManagerChatHeaderPopover',
		components: { Icon },
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			quota: {
				type: Object as PropType<ProviderQuotaSummary | null>,
				default: null,
			},
			title: { type: String, required: true },
			sub: { type: String, default: '' },
			busy: { type: Boolean, default: false },
			managerStartBusy: { type: Boolean, default: false },
			openDecisions: { type: Number, default: 0 },
			questionCount: { type: Number, default: 0 },
			questionsOpen: { type: Boolean, default: false },
			artifactCount: { type: Number, default: 0 },
			talkActive: { type: Boolean, default: false },
			manulVisible: { type: Boolean, default: true },
			pttActive: { type: Boolean, default: false },
			pttHotkey: { type: String, default: 'Alt+Space' },
			canSwitch: { type: Boolean, default: false },
			canOpenFiles: { type: Boolean, default: false },
			canOpenInWindow: { type: Boolean, default: true },
			canPin: { type: Boolean, default: false },
			pinned: { type: Boolean, default: false },
			canRename: { type: Boolean, default: false },
			canStartManager: { type: Boolean, default: false },
			canRestartManager: { type: Boolean, default: false },
			canInterrupt: { type: Boolean, default: false },
			canResume: { type: Boolean, default: false },
			canRestart: { type: Boolean, default: false },
			canFork: { type: Boolean, default: false },
			canStop: { type: Boolean, default: false },
			canDelete: { type: Boolean, default: false },
			exited: { type: Boolean, default: false },
			hideTrigger: { type: Boolean, default: false },
			controlledOpen: { type: Boolean, default: false },
			anchorEl: {
				type: Object as PropType<HTMLElement | null>,
				default: null,
			},
			anchorPoint: {
				type: Object as PropType<{ x: number; y: number } | null>,
				default: null,
			},
		},
		emits: [
			'close',
			'open-in-window',
			'switch',
			'open-decisions',
			'toggle-questions',
			'open-artifacts',
			'open-files',
			'search',
			'toggle-talk',
			'toggle-manul',
			'toggle-pin',
			'ptt-start',
			'ptt-end',
			'rename-start',
			'copy-session-id',
			'start-manager',
			'restart-manager',
			'interrupt',
			'resume',
			'restart',
			'fork',
			'stop',
			'force',
			'delete',
		],
		data() {
			return { open: false, pttHolding: false, fixedTop: 0, fixedLeft: 0 };
		},
		computed: {
			isOpen(): boolean {
				return this.hideTrigger ? this.controlledOpen : this.open;
			},
			fixedStyle(): Record<string, string> {
				return {
					top: `${this.fixedTop}px`,
					left: `${this.fixedLeft}px`,
				};
			},
			roomKey(): string {
				const r = this.info.room;
				return `${r.kind}/${r.machine}/${r.session ?? ''}`;
			},
			attentionCount(): number {
				return this.openDecisions + this.questionCount;
			},
			metaLine(): string {
				const parts = [this.info.project, this.info.branch, this.sub].filter(
					(v): v is string => !!v && v.trim().length > 0,
				);
				return parts.join(' · ');
			},
			hasContext(): boolean {
				return (
					this.info.context_tokens !== undefined ||
					this.info.context_pct !== undefined
				);
			},
			ctxPctClamped(): number {
				const pct = this.info.context_pct ?? 0;
				return Math.max(0, Math.min(100, pct));
			},
			ctxLevel(): string {
				return contextLevel(this.info.context_pct);
			},
			ctxText(): string {
				return contextFull(this.info.context_tokens, this.info.context_pct);
			},
			quotaText(): string {
				if (!this.quota) return '';
				return formatQuotaSummaryText(this.quota, (k, p) =>
					this.$t(k, p ?? {}),
				);
			},
			quotaResetText(): string {
				if (!this.quota) return '';
				return formatQuotaResetLine(this.quota, (k, p) => this.$t(k, p ?? {}));
			},
			quotaTooltip(): string {
				if (!this.quota) return '';
				return formatQuotaTooltip(this.quota, (k, p) => this.$t(k, p ?? {}));
			},
			hasSessionControls(): boolean {
				return (
					this.canStartManager ||
					this.canRestartManager ||
					this.canInterrupt ||
					this.canResume ||
					this.canRestart ||
					this.canFork ||
					(this.canStop && !this.exited) ||
					(this.canDelete && this.exited)
				);
			},
		},
		watch: {
			roomKey(): void {
				this.releasePtt();
				if (this.hideTrigger) {
					void this.$nextTick(() => this.updatePosition());
				} else {
					this.open = false;
				}
			},
			isOpen: {
				immediate: true,
				handler(val: boolean): void {
					if (val && this.hideTrigger) {
						void this.$nextTick(() => this.updatePosition());
					}
				},
			},
			anchorEl(): void {
				if (this.isOpen && this.hideTrigger) {
					void this.$nextTick(() => this.updatePosition());
				}
			},
			anchorPoint(): void {
				if (this.isOpen && this.hideTrigger) {
					void this.$nextTick(() => this.updatePosition());
				}
			},
		},
		mounted() {
			document.addEventListener('pointerdown', this.onDocumentPointer);
			document.addEventListener('keydown', this.onDocumentKey);
			window.addEventListener('resize', this.updatePosition);
			if (this.isOpen && this.hideTrigger) {
				this.updatePosition();
			}
		},
		beforeUnmount() {
			this.releasePtt();
			document.removeEventListener('pointerdown', this.onDocumentPointer);
			document.removeEventListener('keydown', this.onDocumentKey);
			window.removeEventListener('resize', this.updatePosition);
		},
		methods: {
			updatePosition(): void {
				if (!this.hideTrigger || !this.isOpen) return;
				if (!this.anchorEl && !this.anchorPoint) return;
				const margin = 12;
				const pop = this.$refs.popover as HTMLElement | undefined;
				const popRect = pop?.getBoundingClientRect();
				const width = popRect && popRect.width > 0 ? popRect.width : 316;
				const height = popRect && popRect.height > 0 ? popRect.height : 380;
				const vw = window.innerWidth || 1024;
				const vh = window.innerHeight || 768;
				let left: number;
				let top: number;
				if (this.anchorPoint) {
					left = this.anchorPoint.x;
					if (left + width > vw - margin) left = vw - width - margin;
					left = Math.max(margin, left);
					top = this.anchorPoint.y;
					if (top + height > vh - margin) top = vh - height - margin;
					top = Math.max(margin, top);
				} else if (this.anchorEl) {
					const rect = this.anchorEl.getBoundingClientRect();
					left = rect.right + 6;
					if (left + width > vw - margin) left = rect.right - width;
					left = Math.max(
						margin,
						Math.min(left, Math.max(margin, vw - width - margin)),
					);
					top = rect.top;
					if (top + height > vh - margin) top = vh - height - margin;
					top = Math.max(margin, top);
				} else {
					return;
				}
				this.fixedTop = Math.round(top);
				this.fixedLeft = Math.round(left);
			},
			toggle(): void {
				if (this.open) this.releasePtt();
				this.open = !this.open;
			},
			onPttStart(): void {
				this.pttHolding = true;
				this.$emit('ptt-start');
			},
			onPttEnd(): void {
				this.releasePtt();
			},
			releasePtt(): void {
				if (!this.pttHolding) return;
				this.pttHolding = false;
				this.$emit('ptt-end');
			},
			close(): void {
				this.releasePtt();
				if (!this.isOpen) return;
				this.open = false;
				this.$emit('close');
				if (this.hideTrigger) {
					this.anchorEl?.focus?.();
				} else {
					(this.$refs.trigger as HTMLButtonElement | undefined)?.focus();
				}
			},
			focusTrigger(): void {
				(this.$refs.trigger as HTMLButtonElement | undefined)?.focus?.();
			},
			onDocumentKey(event: KeyboardEvent): void {
				if (this.isOpen && event.key === 'Escape') this.close();
			},
			onDocumentPointer(event: Event): void {
				if (!this.isOpen) return;
				const target = event.target as Node | null;
				const pop = this.$refs.popover as HTMLElement | undefined;
				if (target && pop?.contains(target)) return;
				if (target && this.anchorEl?.contains(target)) return;
				if (!this.hideTrigger && target && this.$el?.contains(target)) return;
				this.releasePtt();
				this.open = false;
				this.$emit('close');
			},
			act(name: RoomMenuAction): void {
				this.releasePtt();
				this.open = false;
				this.$emit(name);
				this.$emit('close');
			},
		},
	});
</script>
