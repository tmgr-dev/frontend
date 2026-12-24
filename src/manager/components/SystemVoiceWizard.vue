<template>
	<div
		class="svw"
		role="region"
		:aria-label="$t('manager.systemVoice.wizard.title')"
	>
		<div class="svw-head">
			<div class="svw-head-title">
				<h6>{{ $t('manager.systemVoice.wizard.title') }}</h6>
				<span class="svw-step-meta">
					{{
						$t('manager.systemVoice.wizard.stepOf', {
							current: step,
							total: 4,
						})
					}}
				</span>
			</div>
			<button
				type="button"
				class="svw-close"
				:aria-label="$t('manager.systemVoice.wizard.close')"
				@click="$emit('close')"
			>
				×
			</button>
		</div>

		<ol class="svw-stepper" role="tablist">
			<li
				v-for="item in steps"
				:key="item.num"
				:class="[
					'svw-step-pill',
					{
						active: step === item.num,
						done: stepDone(item.num),
					},
				]"
			>
				<button
					type="button"
					class="svw-step-btn"
					:data-step="item.num"
					:aria-current="step === item.num ? 'step' : undefined"
					@click="goTo(item.num)"
				>
					<span class="svw-step-num">{{
						stepDone(item.num) ? '✓' : item.num
					}}</span>
					<span class="svw-step-label">{{
						$t(`manager.systemVoice.wizard.steps.${item.key}`)
					}}</span>
				</button>
			</li>
		</ol>

		<div v-if="step === 1" class="svw-body svw-step-1">
			<h6 class="svw-step-title">
				{{ $t('manager.systemVoice.wizard.step1.title') }}
			</h6>
			<p class="hint">{{ $t('manager.systemVoice.wizard.step1.subtitle') }}</p>

			<div class="svw-card svw-perm-mic">
				<div class="svw-card-info">
					<span class="svw-card-name">{{ $t('manager.systemVoice.mic') }}</span>
					<span :class="['svw-badge', micGranted ? 'ok' : 'warn']">
						{{
							micGranted
								? `✓ ${$t('manager.systemVoice.granted')}`
								: $t('manager.systemVoice.notGranted')
						}}
					</span>
				</div>
				<button
					v-if="!micGranted"
					type="button"
					class="btn sm primary svw-grant-mic"
					@click="grant('microphone')"
				>
					{{ $t('manager.systemVoice.grant') }}
				</button>
			</div>

			<div class="svw-card svw-perm-ax">
				<div class="svw-card-info">
					<span class="svw-card-name">{{
						$t('manager.systemVoice.accessibility')
					}}</span>
					<span :class="['svw-badge', accessibilityGranted ? 'ok' : 'warn']">
						{{
							accessibilityGranted
								? `✓ ${$t('manager.systemVoice.granted')}`
								: $t('manager.systemVoice.notGranted')
						}}
					</span>
				</div>
				<button
					v-if="!accessibilityGranted"
					type="button"
					class="btn sm primary svw-grant-ax"
					@click="grant('accessibility')"
				>
					{{ $t('manager.systemVoice.grant') }}
				</button>
			</div>

			<p v-if="!accessibilityGranted" class="hint svw-ax-add-hint">
				{{ $t('manager.systemVoice.wizard.step1.accessibilityAddHint') }}
			</p>
			<p v-if="showRestartHint" class="hint svw-restart" role="status">
				{{ $t('manager.systemVoice.restartHint') }}
			</p>
			<p v-if="canEnable" class="svw-ready-note" role="status">
				✓ {{ $t('manager.systemVoice.wizard.step1.ready') }}
			</p>
		</div>

		<div v-else-if="step === 2" class="svw-body svw-step-2">
			<h6 class="svw-step-title">
				{{ $t('manager.systemVoice.wizard.step2.title') }}
			</h6>
			<p class="hint">{{ $t('manager.systemVoice.wizard.step2.subtitle') }}</p>

			<div class="svw-card svw-model-gigaam">
				<div class="svw-card-info">
					<span class="svw-card-name">
						{{ $t('manager.systemVoice.wizard.step2.gigaamTitle') }}
					</span>
					<small class="hint">
						{{ $t('manager.systemVoice.wizard.step2.gigaamHint') }}
					</small>
					<span v-if="otherInstalledModel" class="svw-badge ok svw-other-model">
						✓
						{{
							$t('manager.systemVoice.wizard.step2.otherModelInstalled', {
								model: otherInstalledModel.label,
							})
						}}
					</span>
				</div>
				<div class="svw-card-action">
					<span v-if="gigaam.installed" class="svw-badge ok svw-gigaam-ok">
						✓ {{ $t('manager.systemVoice.wizard.installed') }}
					</span>
					<button
						v-else-if="gigaam.installing"
						type="button"
						class="btn sm svw-gigaam-cancel"
						@click="sttModels.cancel('gigaam')"
					>
						{{ $t('manager.systemVoice.wizard.cancel') }}
					</button>
					<button
						v-else-if="gigaam.error"
						type="button"
						class="btn sm svw-gigaam-retry"
						@click="installGigaam"
					>
						{{ $t('manager.systemVoice.wizard.retry') }}
					</button>
					<button
						v-else
						type="button"
						class="btn sm primary svw-gigaam-install"
						:disabled="!gigaam.supported"
						@click="installGigaam"
					>
						{{ $t('manager.systemVoice.wizard.install') }}
					</button>
				</div>
				<div v-if="gigaam.installing" class="svw-progress-row">
					<progress
						class="svw-progress svw-gigaam-bar"
						max="1"
						:value="gigaam.progress"
					></progress>
					<small class="svw-gigaam-percent">
						{{
							$t('manager.systemVoice.wizard.installing', {
								percent: Math.round(gigaam.progress * 100),
							})
						}}
					</small>
				</div>
				<p
					v-if="gigaam.error && !gigaam.installed"
					class="mgr-error svw-progress-row"
					role="alert"
				>
					{{ gigaam.error }}
				</p>
			</div>

			<div class="svw-card svw-model-denoiser">
				<div class="svw-card-info">
					<span class="svw-card-name">
						{{ $t('manager.systemVoice.wizard.step2.denoiserTitle') }}
					</span>
					<small class="hint">
						{{ $t('manager.systemVoice.wizard.step2.denoiserHint') }}
					</small>
				</div>
				<div class="svw-card-action">
					<span v-if="denoiser.installed" class="svw-badge ok svw-denoiser-ok">
						✓ {{ $t('manager.systemVoice.wizard.installed') }}
					</span>
					<button
						v-else-if="denoiser.installing"
						type="button"
						class="btn sm svw-denoiser-cancel"
						@click="sttDenoiser.cancel()"
					>
						{{ $t('manager.systemVoice.wizard.cancel') }}
					</button>
					<button
						v-else-if="denoiser.error"
						type="button"
						class="btn sm svw-denoiser-retry"
						@click="installDenoiser"
					>
						{{ $t('manager.systemVoice.wizard.retry') }}
					</button>
					<button
						v-else
						type="button"
						class="btn sm primary svw-denoiser-install"
						:disabled="!denoiser.supported"
						@click="installDenoiser"
					>
						{{ $t('manager.systemVoice.wizard.install') }}
					</button>
				</div>
				<div v-if="denoiser.installing" class="svw-progress-row">
					<progress
						class="svw-progress svw-denoiser-bar"
						max="1"
						:value="denoiser.progress"
					></progress>
					<small class="svw-denoiser-percent">
						{{
							$t('manager.systemVoice.wizard.installing', {
								percent: Math.round(denoiser.progress * 100),
							})
						}}
					</small>
				</div>
				<p
					v-if="denoiser.error && !denoiser.installed"
					class="mgr-error svw-progress-row"
					role="alert"
				>
					{{ denoiser.error }}
				</p>
			</div>

			<p v-if="hasAnyLocalModel && denoiser.installed" class="svw-ready-note">
				✓ {{ $t('manager.systemVoice.wizard.step2.allReady') }}
			</p>
		</div>

		<div v-else-if="step === 3" class="svw-body svw-step-3">
			<h6 class="svw-step-title">
				{{ $t('manager.systemVoice.wizard.step3.title') }}
			</h6>
			<p class="hint">{{ $t('manager.systemVoice.wizard.step3.subtitle') }}</p>

			<label class="svw-toggle-card">
				<input
					class="svw-enable-toggle"
					type="checkbox"
					:checked="systemVoice.settings.enabled"
					:disabled="!canEnable && !systemVoice.settings.enabled"
					@change="onFlag('enabled', $event)"
				/>
				<span class="svw-toggle-text">
					<strong>{{ $t('manager.systemVoice.enable') }}</strong>
					<small
						v-if="!canEnable && !systemVoice.settings.enabled"
						class="hint"
					>
						{{ $t('manager.systemVoice.enableLocked') }}
					</small>
				</span>
			</label>

			<label class="svw-field">
				<span class="svw-field-label">{{
					$t('manager.systemVoice.hotkey')
				}}</span>
				<input
					class="svw-hotkey-input"
					type="text"
					readonly
					:value="systemVoice.settings.hotkey"
					:placeholder="$t('manager.systemVoice.hotkeyCapture')"
					@keydown="onHotkeyKey"
				/>
				<small class="hint">{{
					$t('manager.systemVoice.wizard.step3.hotkeyHint')
				}}</small>
			</label>
			<p v-if="hotkeyProblem" class="hint svw-hotkey-problem" role="alert">
				{{
					$t(
						hotkeyProblem === 'reserved'
							? 'manager.systemVoice.hotkeyReserved'
							: 'manager.systemVoice.hotkeyNeedsModifier',
					)
				}}
			</p>
			<p
				v-if="liveStatus && liveStatus.hotkeyError"
				class="mgr-error"
				role="alert"
			>
				{{
					$t('manager.systemVoice.hotkeyError', {
						error: liveStatus.hotkeyError,
					})
				}}
			</p>

			<div class="svw-field">
				<span class="svw-field-label">{{
					$t('manager.systemVoice.triggerMode')
				}}</span>
				<div
					class="svw-segmented svw-trigger-mode"
					role="radiogroup"
					:aria-label="$t('manager.systemVoice.triggerMode')"
				>
					<button
						type="button"
						role="radio"
						data-mode="hold"
						:aria-checked="systemVoice.settings.triggerMode === 'hold'"
						:class="[
							'svw-seg-btn',
							{ active: systemVoice.settings.triggerMode === 'hold' },
						]"
						@click="onTriggerMode('hold')"
					>
						{{ $t('manager.systemVoice.triggerModeHold') }}
					</button>
					<button
						type="button"
						role="radio"
						data-mode="toggle"
						:aria-checked="systemVoice.settings.triggerMode === 'toggle'"
						:class="[
							'svw-seg-btn',
							{ active: systemVoice.settings.triggerMode === 'toggle' },
						]"
						@click="onTriggerMode('toggle')"
					>
						{{ $t('manager.systemVoice.triggerModeToggle') }}
					</button>
				</div>
			</div>

			<label class="vt-row svw-pause-row">
				<input
					class="svw-pause-media"
					type="checkbox"
					:checked="systemVoice.settings.pauseMediaDuringDictation"
					@change="onFlag('pauseMediaDuringDictation', $event)"
				/>
				<span>{{ $t('manager.systemVoice.pauseMedia') }}</span>
			</label>
		</div>

		<div v-else class="svw-body svw-step-4">
			<h6 class="svw-step-title">
				{{ $t('manager.systemVoice.wizard.step4.title') }}
			</h6>
			<p class="hint">{{ $t('manager.systemVoice.wizard.step4.subtitle') }}</p>

			<div class="svw-instruction-row">
				<p class="svw-instruction">
					{{
						$t(
							systemVoice.settings.triggerMode === 'toggle'
								? 'manager.systemVoice.wizard.step4.instructionToggle'
								: 'manager.systemVoice.wizard.step4.instruction',
							{
								hotkey: systemVoice.settings.hotkey,
							},
						)
					}}
				</p>
				<span
					:class="['svw-state-badge', `is-${currentState}`]"
					:data-state="currentState"
					role="status"
				>
					<span class="svw-state-dot"></span>
					{{ stateLabel }}
				</span>
			</div>

			<div
				v-if="!systemVoice.settings.enabled && canEnable"
				class="svw-enable-reminder"
			>
				<span>{{ $t('manager.systemVoice.wizard.step4.notEnabledHint') }}</span>
				<button
					type="button"
					class="btn sm primary svw-quick-enable"
					@click="save({ enabled: true })"
				>
					{{ $t('manager.systemVoice.wizard.step4.enableNow') }}
				</button>
			</div>

			<textarea
				ref="sandbox"
				v-model="sandboxText"
				class="svw-sandbox"
				rows="4"
				:placeholder="$t('manager.systemVoice.wizard.step4.sandboxPlaceholder')"
			></textarea>

			<div v-if="testSucceeded" class="svw-success" role="status">
				<span class="svw-success-icon">✓</span>
				<span>{{ $t('manager.systemVoice.wizard.step4.success') }}</span>
			</div>
		</div>

		<p v-if="saveError" class="mgr-error svw-save-error" role="alert">
			{{ $t('manager.systemVoice.saveFailed', { error: saveError }) }}
		</p>

		<div class="svw-foot">
			<button
				v-if="step > 1"
				type="button"
				class="btn sm svw-back"
				@click="goTo(step - 1)"
			>
				{{ $t('manager.systemVoice.wizard.back') }}
			</button>
			<div class="svw-foot-right">
				<button
					v-if="step === 1 && !canEnable"
					type="button"
					class="btn sm svw-skip"
					@click="goTo(2)"
				>
					{{ $t('manager.systemVoice.wizard.skip') }}
				</button>
				<button
					v-if="step < 4"
					type="button"
					class="btn sm primary svw-next"
					:disabled="step === 1 && !canEnable"
					@click="goTo(step + 1)"
				>
					{{ $t('manager.systemVoice.wizard.next') }}
				</button>
				<button
					v-else
					type="button"
					:class="['btn sm svw-finish', { primary: testSucceeded }]"
					@click="finish"
				>
					{{ $t('manager.systemVoice.wizard.finish') }}
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { isDesktopApp } from '../../utils/desktop';
	import {
		eventToAccelerator,
		validateAccelerator,
	} from '../../utils/desktopShortcuts';
	import {
		canEnableSystemVoice,
		fetchSystemVoiceStatus,
		pushSystemVoiceSettings,
		requestSystemVoicePermission,
		subscribeSystemVoiceState,
		SYSTEM_VOICE_WIZARD_COMPLETED_KEY,
		systemVoice,
		type SystemVoicePermission,
		type SystemVoiceSettings,
		type SystemVoiceState,
		type SystemVoiceStatus,
		type TriggerMode,
	} from '../stt/systemVoice';
	import {
		sttDenoiser,
		sttModels,
		sttSettings,
		type SttModelInfo,
	} from '../stt/talkMode';

	const POLL_MS = 1000;
	const RESTART_HINT_POLLS = 3;

	type FlagKey = 'enabled' | 'pauseMediaDuringDictation';

	export default defineComponent({
		name: 'SystemVoiceWizard',
		props: {
			status: {
				type: Object as PropType<SystemVoiceStatus | null>,
				default: null,
			},
		},
		emits: ['close', 'complete', 'status-change'],
		data() {
			return {
				systemVoice,
				sttModels,
				sttDenoiser,
				step: 1,
				localStatus: this.status as SystemVoiceStatus | null,
				saveError: null as string | null,
				hotkeyProblem: null as 'needs-modifier' | 'reserved' | null,
				accessibilityPolls: null as number | null,
				pollTimer: null as ReturnType<typeof setInterval> | null,
				unlisten: null as (() => void) | null,
				sandboxText: '',
				sawActiveDictation: false,
				dictationCompleted: false,
				steps: [
					{ num: 1, key: 'permissions' },
					{ num: 2, key: 'models' },
					{ num: 3, key: 'hotkey' },
					{ num: 4, key: 'test' },
				],
			};
		},
		computed: {
			liveStatus(): SystemVoiceStatus | null {
				return this.localStatus ?? this.status;
			},
			micGranted(): boolean {
				return this.liveStatus?.mic === 'granted';
			},
			accessibilityGranted(): boolean {
				return this.liveStatus?.accessibility === true;
			},
			canEnable(): boolean {
				return canEnableSystemVoice(this.liveStatus);
			},
			showRestartHint(): boolean {
				return (
					this.accessibilityPolls !== null &&
					this.accessibilityPolls >= RESTART_HINT_POLLS &&
					!this.accessibilityGranted
				);
			},
			gigaam(): SttModelInfo {
				const found = sttModels.items.find((m) => m.model === 'gigaam');
				return (
					found ?? {
						model: 'gigaam',
						label: 'GigaAM v4',
						supported: true,
						installed: false,
						installing: false,
						sizeBytes: 247_400_177,
						progress: 0,
						error: null,
					}
				);
			},
			otherInstalledModel(): SttModelInfo | null {
				if (this.gigaam.installed) return null;
				return (
					sttModels.items.find((m) => m.model !== 'gigaam' && m.installed) ??
					null
				);
			},
			hasAnyLocalModel(): boolean {
				return this.gigaam.installed || this.otherInstalledModel !== null;
			},
			denoiser() {
				return sttDenoiser.info;
			},
			currentState(): SystemVoiceState {
				return this.liveStatus?.state ?? 'idle';
			},
			stateLabel(): string {
				const map: Record<SystemVoiceState, string> = {
					idle: 'manager.systemVoice.wizard.step4.stateIdle',
					listening: 'manager.systemVoice.wizard.step4.stateListening',
					transcribing: 'manager.systemVoice.wizard.step4.stateTranscribing',
					executing: 'manager.systemVoice.wizard.step4.stateExecuting',
					paused: 'manager.systemVoice.wizard.step4.statePaused',
					error: 'manager.systemVoice.wizard.step4.stateError',
				};
				return this.$t(map[this.currentState]) as string;
			},
			testSucceeded(): boolean {
				return this.sandboxText.trim().length > 0 || this.dictationCompleted;
			},
		},
		watch: {
			status(next: SystemVoiceStatus | null) {
				if (next) this.applyIncomingStatus(next);
			},
			step(next: number) {
				if (next === 4) {
					void this.$nextTick(() => {
						(this.$refs.sandbox as HTMLTextAreaElement | undefined)?.focus();
					});
				}
			},
		},
		async mounted() {
			if (!isDesktopApp()) return;
			if (!this.localStatus) {
				await this.refreshStatus();
			}
			void sttModels.refresh();
			void sttDenoiser.refresh();
			this.unlisten = await subscribeSystemVoiceState((next) => {
				this.applyIncomingStatus(next);
				this.$emit('status-change', next);
			}).catch(() => null);
			this.pollTimer = setInterval(() => {
				if (this.step === 1 && !this.canEnable) {
					void this.refreshStatus();
				}
			}, POLL_MS);
		},
		beforeUnmount() {
			if (this.pollTimer) clearInterval(this.pollTimer);
			this.unlisten?.();
		},
		methods: {
			stepDone(num: number): boolean {
				if (num === 1) return this.canEnable;
				if (num === 2) return this.hasAnyLocalModel && this.denoiser.installed;
				if (num === 3) return this.systemVoice.settings.enabled;
				return this.testSucceeded;
			},
			goTo(num: number): void {
				this.step = Math.max(1, Math.min(4, num));
			},
			applyIncomingStatus(next: SystemVoiceStatus): void {
				if (
					next.state === 'listening' ||
					next.state === 'transcribing' ||
					next.state === 'executing'
				) {
					this.sawActiveDictation = true;
				} else if (
					this.sawActiveDictation &&
					next.state === 'idle' &&
					!next.lastError &&
					this.step === 4
				) {
					this.dictationCompleted = true;
				}
				this.localStatus = next;
			},
			async refreshStatus(): Promise<void> {
				try {
					const next = await fetchSystemVoiceStatus();
					this.applyIncomingStatus(next);
					this.$emit('status-change', next);
				} catch {
					return;
				}
				if (this.accessibilityPolls === null) return;
				if (this.accessibilityGranted) {
					this.accessibilityPolls = null;
				} else {
					this.accessibilityPolls = Math.min(
						this.accessibilityPolls + 1,
						RESTART_HINT_POLLS,
					);
				}
			},
			async grant(kind: SystemVoicePermission): Promise<void> {
				this.saveError = null;
				if (kind === 'accessibility') this.accessibilityPolls = 0;
				try {
					await requestSystemVoicePermission(kind);
				} catch (e) {
					this.saveError = String(e);
				}
				await this.refreshStatus();
			},
			async installGigaam(): Promise<void> {
				await sttModels.install('gigaam');
				if (this.gigaam.installed) {
					await sttSettings.patch({ engine: 'local', localModel: 'gigaam' });
				}
			},
			async installDenoiser(): Promise<void> {
				await sttDenoiser.install();
				if (this.denoiser.installed) {
					await sttSettings.patch({ denoiseEnabled: true });
				}
			},
			async save(patch: Partial<SystemVoiceSettings>): Promise<void> {
				systemVoice.update(patch);
				this.saveError = null;
				try {
					const next = await pushSystemVoiceSettings();
					this.applyIncomingStatus(next);
					this.$emit('status-change', next);
				} catch (e) {
					this.saveError = String(e);
				}
			},
			onFlag(key: FlagKey, event: Event): void {
				const checked = (event.target as HTMLInputElement).checked;
				void this.save({ [key]: checked } as Partial<SystemVoiceSettings>);
			},
			onHotkeyKey(event: KeyboardEvent): void {
				const accelerator = eventToAccelerator(event);
				if (!accelerator) return;
				event.preventDefault();
				const problem = validateAccelerator(accelerator);
				this.hotkeyProblem = problem;
				if (problem) return;
				void this.save({ hotkey: accelerator });
			},
			onTriggerMode(mode: TriggerMode): void {
				if (this.systemVoice.settings.triggerMode === mode) return;
				void this.save({ triggerMode: mode });
			},
			finish(): void {
				try {
					globalThis.localStorage?.setItem(
						SYSTEM_VOICE_WIZARD_COMPLETED_KEY,
						'1',
					);
				} catch {
					// storage unavailable
				}
				this.$emit('complete');
				this.$emit('close');
			},
		},
	});
</script>

<style scoped>
	.svw {
		margin: 10px 0 14px;
		padding: 14px;
		border-radius: 10px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
		background: var(--bg-soft, rgba(255, 255, 255, 0.04));
	}
	.svw-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin-bottom: 10px;
	}
	.svw-head-title {
		display: flex;
		align-items: baseline;
		gap: 8px;
	}
	.svw-head-title h6 {
		margin: 0;
		font-size: 13px;
		font-weight: 600;
	}
	.svw-step-meta {
		font-size: 11px;
		opacity: 0.7;
	}
	.svw-close {
		background: none;
		border: 0;
		color: inherit;
		font-size: 18px;
		line-height: 1;
		cursor: pointer;
		opacity: 0.7;
		padding: 2px 6px;
	}
	.svw-close:hover {
		opacity: 1;
	}
	.svw-stepper {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 6px;
		list-style: none;
		margin: 0 0 14px;
		padding: 0;
	}
	.svw-step-btn {
		width: 100%;
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 6px 8px;
		border-radius: 7px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
		background: transparent;
		color: inherit;
		font-size: 11px;
		cursor: pointer;
		text-align: left;
		opacity: 0.75;
	}
	.svw-step-pill.active .svw-step-btn {
		opacity: 1;
		border-color: var(--accent, #3b82f6);
		background: color-mix(in srgb, var(--accent, #3b82f6) 14%, transparent);
	}
	.svw-step-pill.done .svw-step-num {
		background: var(--ok, #16a34a);
		color: #fff;
	}
	.svw-step-num {
		width: 18px;
		height: 18px;
		border-radius: 999px;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		font-size: 10px;
		font-weight: 700;
		flex-shrink: 0;
		background: var(--border, rgba(255, 255, 255, 0.12));
	}
	.svw-step-label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.svw-body {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	.svw-step-title {
		margin: 0;
		font-size: 13px;
		font-weight: 600;
	}
	.svw-card {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 10px 12px;
		border-radius: 8px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.1));
		background: var(--bg, rgba(0, 0, 0, 0.12));
	}
	.svw-card-info {
		display: flex;
		flex-direction: column;
		gap: 3px;
		flex: 1;
		min-width: 0;
	}
	.svw-card-name {
		font-weight: 600;
		font-size: 12px;
	}
	.svw-card-action {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.svw-badge {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		font-size: 11px;
		font-weight: 600;
		padding: 2px 8px;
		border-radius: 999px;
		width: fit-content;
	}
	.svw-badge.ok {
		background: color-mix(in srgb, var(--ok, #16a34a) 18%, transparent);
		color: var(--ok, #22c55e);
	}
	.svw-badge.warn {
		background: color-mix(in srgb, var(--warn, #f59e0b) 18%, transparent);
		color: var(--warn, #f59e0b);
	}
	.svw-progress-row {
		flex-basis: 100%;
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.svw-progress {
		flex: 1;
		height: 6px;
	}
	.svw-ready-note {
		margin: 2px 0 0;
		font-size: 12px;
		color: var(--ok, #22c55e);
	}
	.svw-toggle-card {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		padding: 12px;
		border-radius: 8px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
		background: var(--bg, rgba(0, 0, 0, 0.12));
		cursor: pointer;
	}
	.svw-toggle-card input {
		margin-top: 2px;
		transform: scale(1.15);
	}
	.svw-toggle-text {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.svw-field {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.svw-field-label {
		font-weight: 600;
		font-size: 12px;
	}
	.svw-hotkey-input {
		font-family: var(--mono, ui-monospace, monospace);
	}
	.svw-instruction-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		flex-wrap: wrap;
	}
	.svw-instruction {
		margin: 0;
		font-size: 12px;
		font-weight: 600;
	}
	.svw-state-badge {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 3px 10px;
		border-radius: 999px;
		font-size: 11px;
		font-weight: 600;
		background: var(--border, rgba(255, 255, 255, 0.1));
	}
	.svw-state-dot {
		width: 7px;
		height: 7px;
		border-radius: 999px;
		background: currentColor;
	}
	.svw-state-badge.is-listening {
		background: color-mix(in srgb, var(--ok, #16a34a) 20%, transparent);
		color: var(--ok, #22c55e);
	}
	.svw-state-badge.is-transcribing,
	.svw-state-badge.is-executing {
		background: color-mix(in srgb, var(--accent, #3b82f6) 20%, transparent);
		color: var(--accent, #3b82f6);
	}
	.svw-state-badge.is-error {
		background: color-mix(in srgb, var(--err, #ef4444) 20%, transparent);
		color: var(--err, #ef4444);
	}
	.svw-enable-reminder {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 8px 10px;
		border-radius: 8px;
		font-size: 12px;
		background: color-mix(in srgb, var(--warn, #f59e0b) 14%, transparent);
	}
	.svw-sandbox {
		width: 100%;
		padding: 10px;
		border-radius: 8px;
		resize: vertical;
		font-size: 13px;
	}
	.svw-success {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 10px 12px;
		border-radius: 8px;
		font-size: 12px;
		font-weight: 600;
		background: color-mix(in srgb, var(--ok, #16a34a) 18%, transparent);
		border: 1px solid color-mix(in srgb, var(--ok, #16a34a) 45%, transparent);
		color: var(--ok, #22c55e);
	}
	.svw-success-icon {
		font-size: 14px;
	}
	.svw-foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin-top: 14px;
		padding-top: 10px;
		border-top: 1px solid var(--border, rgba(255, 255, 255, 0.08));
	}
	.svw-foot-right {
		display: flex;
		align-items: center;
		gap: 8px;
		margin-left: auto;
	}
	.svw-segmented {
		display: inline-flex;
		align-self: flex-start;
		border-radius: 7px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.14));
		overflow: hidden;
		background: var(--bg-soft, rgba(255, 255, 255, 0.04));
	}
	.svw-seg-btn {
		border: 0;
		background: transparent;
		color: inherit;
		font-size: 12px;
		padding: 5px 12px;
		cursor: pointer;
		opacity: 0.78;
	}
	.svw-seg-btn.active {
		background: var(--accent, #3b82f6);
		color: #fff;
		opacity: 1;
		font-weight: 600;
	}
</style>
