<template>
	<div v-if="visible" class="svc">
		<div class="svc-head">
			<h5>{{ $t('manager.systemVoice.title') }}</h5>
			<button
				type="button"
				class="btn sm svc-wizard-btn"
				@click="wizardOpen = !wizardOpen"
			>
				{{ $t('manager.systemVoice.wizard.openButton') }}
			</button>
		</div>
		<p class="hint">{{ $t('manager.systemVoice.intro') }}</p>

		<div v-if="showWizardBanner" class="svc-wizard-banner" role="region">
			<button
				type="button"
				class="svc-wizard-banner-cta"
				@click="wizardOpen = true"
			>
				{{ $t('manager.systemVoice.wizard.bannerTitle') }}
			</button>
			<button
				type="button"
				class="svc-wizard-banner-dismiss"
				:aria-label="$t('manager.systemVoice.wizard.bannerDismiss')"
				@click="dismissWizardBanner"
			>
				×
			</button>
		</div>

		<SystemVoiceWizard
			v-if="wizardOpen"
			:status="status"
			@close="wizardOpen = false"
			@complete="onWizardComplete"
			@status-change="status = $event"
		/>

		<p class="svc-label">{{ $t('manager.systemVoice.permissionsTitle') }}</p>
		<div class="vt-row svc-perm svc-perm-mic">
			<span>{{ $t('manager.systemVoice.mic') }}</span>
			<span class="svc-check">{{
				micGranted
					? $t('manager.systemVoice.granted')
					: $t('manager.systemVoice.notGranted')
			}}</span>
			<button
				v-if="!micGranted"
				type="button"
				class="btn sm svc-grant-mic"
				@click="grant('microphone')"
			>
				{{ $t('manager.systemVoice.grant') }}
			</button>
		</div>
		<div class="vt-row svc-perm svc-perm-ax">
			<span>{{ $t('manager.systemVoice.accessibility') }}</span>
			<span class="svc-check">{{
				accessibilityGranted
					? $t('manager.systemVoice.granted')
					: $t('manager.systemVoice.notGranted')
			}}</span>
			<button
				v-if="!accessibilityGranted"
				type="button"
				class="btn sm svc-grant-ax"
				@click="grant('accessibility')"
			>
				{{ $t('manager.systemVoice.grant') }}
			</button>
		</div>
		<p v-if="showRestartHint" class="hint svc-restart" role="status">
			{{ $t('manager.systemVoice.restartHint') }}
		</p>

		<label class="vt-row">
			<input
				class="svc-enabled"
				type="checkbox"
				:checked="systemVoice.settings.enabled"
				:disabled="!canEnable && !systemVoice.settings.enabled"
				@change="onFlag('enabled', $event)"
			/>
			<span>{{ $t('manager.systemVoice.enable') }}</span>
		</label>
		<p v-if="!canEnable && !systemVoice.settings.enabled" class="hint">
			{{ $t('manager.systemVoice.enableLocked') }}
		</p>

		<label class="vt-row svc-hotkey-row">
			<span>{{ $t('manager.systemVoice.hotkey') }}</span>
			<input
				class="svc-hotkey"
				type="text"
				readonly
				:value="systemVoice.settings.hotkey"
				:placeholder="$t('manager.systemVoice.hotkeyCapture')"
				@keydown="onHotkeyKey"
			/>
		</label>
		<p v-if="hotkeyProblem" class="hint svc-hotkey-problem" role="alert">
			{{
				$t(
					hotkeyProblem === 'reserved'
						? 'manager.systemVoice.hotkeyReserved'
						: 'manager.systemVoice.hotkeyNeedsModifier',
				)
			}}
		</p>
		<p v-if="status && status.hotkeyError" class="mgr-error" role="alert">
			{{ $t('manager.systemVoice.hotkeyError', { error: status.hotkeyError }) }}
		</p>

		<div class="vt-row svc-trigger-row">
			<span>{{ $t('manager.systemVoice.triggerMode') }}</span>
			<div
				class="svc-segmented svc-trigger-mode"
				role="radiogroup"
				:aria-label="$t('manager.systemVoice.triggerMode')"
			>
				<button
					type="button"
					role="radio"
					data-mode="hold"
					:aria-checked="systemVoice.settings.triggerMode === 'hold'"
					:class="[
						'svc-seg-btn',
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
						'svc-seg-btn',
						{ active: systemVoice.settings.triggerMode === 'toggle' },
					]"
					@click="onTriggerMode('toggle')"
				>
					{{ $t('manager.systemVoice.triggerModeToggle') }}
				</button>
			</div>
		</div>

		<div class="svc-action-section">
			<p class="svc-label">{{ $t('manager.systemVoice.actionTitle') }}</p>
			<p class="hint">{{ $t('manager.systemVoice.actionIntro') }}</p>

			<label class="vt-row">
				<input
					class="svc-action-enabled"
					type="checkbox"
					:checked="systemVoice.settings.actionEnabled"
					:disabled="!micGranted && !systemVoice.settings.actionEnabled"
					@change="onFlag('actionEnabled', $event)"
				/>
				<span>{{ $t('manager.systemVoice.actionEnable') }}</span>
			</label>
			<p v-if="!micGranted && !systemVoice.settings.actionEnabled" class="hint">
				{{ $t('manager.systemVoice.actionEnableLocked') }}
			</p>

			<label class="vt-row svc-hotkey-row">
				<span>{{ $t('manager.systemVoice.actionHotkey') }}</span>
				<input
					class="svc-action-hotkey"
					type="text"
					readonly
					:value="systemVoice.settings.actionHotkey"
					:placeholder="$t('manager.systemVoice.hotkeyCapture')"
					@keydown="onActionHotkeyKey"
				/>
			</label>
			<p
				v-if="actionHotkeyProblem"
				class="hint svc-action-hotkey-problem"
				role="alert"
			>
				{{
					$t(
						actionHotkeyProblem === 'collision'
							? 'manager.systemVoice.actionHotkeyCollision'
							: actionHotkeyProblem === 'reserved'
								? 'manager.systemVoice.hotkeyReserved'
								: 'manager.systemVoice.hotkeyNeedsModifier',
					)
				}}
			</p>
			<p
				v-if="status && status.actionHotkeyError"
				class="mgr-error"
				role="alert"
			>
				{{
					$t('manager.systemVoice.hotkeyError', {
						error: status.actionHotkeyError,
					})
				}}
			</p>

			<label class="vt-row svc-default-page-row">
				<span>{{ $t('manager.systemVoice.actionDefaultPage') }}</span>
				<input
					class="svc-action-default-page"
					type="text"
					:value="systemVoice.settings.actionDefaultPage"
					:placeholder="$t('manager.systemVoice.actionDefaultPagePlaceholder')"
					@change="onActionDefaultPage"
				/>
			</label>
			<p class="hint">{{ $t('manager.systemVoice.actionExamplesHint') }}</p>
		</div>

		<div class="svc-action-section svc-meeting-section">
			<p class="svc-label">{{ $t('manager.systemVoice.meetingTitle') }}</p>
			<p class="hint">{{ $t('manager.systemVoice.meetingIntro') }}</p>

			<label class="vt-row">
				<input
					class="svc-meeting-enabled"
					type="checkbox"
					:checked="meetingHotkeyEnabled"
					@change="onMeetingHotkeyToggle"
				/>
				<span>{{ $t('manager.systemVoice.meetingEnable') }}</span>
			</label>

			<label class="vt-row svc-hotkey-row">
				<span>{{ $t('manager.systemVoice.meetingHotkey') }}</span>
				<input
					class="svc-meeting-hotkey"
					type="text"
					readonly
					:value="meetingHotkey"
					:placeholder="$t('manager.systemVoice.hotkeyCapture')"
					@keydown="onMeetingHotkeyKey"
				/>
			</label>
			<p
				v-if="meetingHotkeyProblem"
				class="hint svc-meeting-hotkey-problem"
				role="alert"
			>
				{{
					$t(
						meetingHotkeyProblem === 'collision'
							? 'manager.systemVoice.meetingHotkeyCollision'
							: meetingHotkeyProblem === 'reserved'
								? 'manager.systemVoice.hotkeyReserved'
								: 'manager.systemVoice.hotkeyNeedsModifier',
					)
				}}
			</p>
			<p v-if="meetingHotkeyError" class="mgr-error" role="alert">
				{{
					$t('manager.systemVoice.hotkeyError', {
						error: meetingHotkeyError,
					})
				}}
			</p>
		</div>

		<label class="vt-row">
			<input
				class="svc-switch"
				type="checkbox"
				:checked="systemVoice.settings.switchCommandEnabled"
				@change="onFlag('switchCommandEnabled', $event)"
			/>
			<span>{{ $t('manager.systemVoice.switchApps') }}</span>
		</label>

		<label class="vt-row">
			<input
				class="svc-send"
				type="checkbox"
				:checked="systemVoice.settings.sendCommandEnabled"
				@change="onFlag('sendCommandEnabled', $event)"
			/>
			<span>{{ $t('manager.systemVoice.sendCommand') }}</span>
		</label>
		<p class="hint">{{ $t('manager.systemVoice.sendCommandHint') }}</p>

		<label class="vt-row svc-aliases-row">
			<span>{{ $t('manager.systemVoice.aliases') }}</span>
			<textarea
				class="svc-aliases"
				rows="3"
				spellcheck="false"
				:value="systemVoice.settings.aliases"
				:placeholder="$t('manager.systemVoice.aliasesPlaceholder')"
				@change="onAliases"
			></textarea>
		</label>
		<p class="hint">{{ $t('manager.systemVoice.aliasesHint') }}</p>

		<label class="vt-row svc-blocked-row">
			<span>{{ $t('manager.systemVoice.blockedApps') }}</span>
			<textarea
				class="svc-blocked"
				rows="3"
				spellcheck="false"
				:value="systemVoice.settings.blockedApps.join('\n')"
				:placeholder="$t('manager.systemVoice.blockedAppsPlaceholder')"
				@change="onBlockedApps"
			></textarea>
		</label>
		<p class="hint">{{ $t('manager.systemVoice.blockedAppsHint') }}</p>

		<label class="vt-row">
			<input
				class="svc-cues"
				type="checkbox"
				:checked="systemVoice.settings.cues"
				@change="onFlag('cues', $event)"
			/>
			<span>{{ $t('manager.systemVoice.cues') }}</span>
		</label>

		<label class="vt-row">
			<input
				class="svc-pause-media"
				type="checkbox"
				:checked="systemVoice.settings.pauseMediaDuringDictation"
				@change="onFlag('pauseMediaDuringDictation', $event)"
			/>
			<span>{{ $t('manager.systemVoice.pauseMedia') }}</span>
		</label>

		<label class="vt-row">
			<input
				class="svc-pin-target"
				type="checkbox"
				:checked="systemVoice.settings.pinTargetWindow"
				@change="onFlag('pinTargetWindow', $event)"
			/>
			<span>{{ $t('manager.systemVoice.pinTargetWindow') }}</span>
		</label>

		<label class="vt-row">
			<input
				class="svc-follow-layout-lang"
				type="checkbox"
				:checked="systemVoice.settings.followKeyboardLayoutLang"
				@change="onFlag('followKeyboardLayoutLang', $event)"
			/>
			<span>{{ $t('manager.systemVoice.followKeyboardLayoutLang') }}</span>
		</label>

		<label class="vt-row">
			<input
				class="svc-live-preview"
				type="checkbox"
				:checked="systemVoice.settings.liveStreamingPreview"
				@change="onFlag('liveStreamingPreview', $event)"
			/>
			<span>{{ $t('manager.systemVoice.liveStreamingPreview') }}</span>
		</label>

		<label class="vt-row">
			<span>{{ $t('manager.systemVoice.microphone') }}</span>
			<select
				class="svc-device"
				:value="systemVoice.settings.inputDeviceName"
				@change="onDevice"
			>
				<option value="">{{ $t('manager.systemVoice.systemDefault') }}</option>
				<option v-for="name in deviceOptions" :key="name" :value="name">
					{{ name }}
				</option>
			</select>
		</label>

		<p v-if="status" class="hint svc-status" role="status">
			{{
				$t('manager.systemVoice.stateLine', {
					state: $t(`manager.systemVoice.state.${status.state}`),
				})
			}}
			<span v-if="status.lastCommand" class="svc-last-command">
				{{
					$t('manager.systemVoice.lastCommand', { command: status.lastCommand })
				}}
			</span>
			<span v-if="status.lastError" class="svc-last-error">
				{{ $t('manager.systemVoice.lastError', { error: status.lastError }) }}
				<button
					v-if="status.canRetry"
					type="button"
					class="btn sm svc-retry-last"
					@click="retryLast"
				>
					{{ $t('manager.systemVoice.retryLast') }}
				</button>
			</span>
		</p>
		<p class="hint">{{ $t('manager.systemVoice.privacyNote') }}</p>
		<p v-if="saveError" class="mgr-error" role="alert">
			{{ $t('manager.systemVoice.saveFailed', { error: saveError }) }}
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { isDesktopApp } from '../../utils/desktop';
	import {
		eventToAccelerator,
		validateAccelerator,
	} from '../../utils/desktopShortcuts';
	import {
		canEnableSystemVoice,
		fetchSystemVoiceStatus,
		listSystemVoiceInputDevices,
		pushSystemVoiceSettings,
		requestSystemVoicePermission,
		retryLastSystemVoice,
		subscribeSystemVoiceState,
		SYSTEM_VOICE_WIZARD_COMPLETED_KEY,
		systemVoice,
		type SystemVoicePermission,
		type SystemVoiceSettings,
		type SystemVoiceStatus,
		type TriggerMode,
	} from '../stt/systemVoice';
	import { invoke } from '@tauri-apps/api/core';
	import { sttModels } from '../stt/talkMode';
	import SystemVoiceWizard from './SystemVoiceWizard.vue';

	interface RecorderHotkeyStatus {
		enabled: boolean;
		hotkey: string;
		ok: boolean;
		error?: string | null;
	}

	const DEFAULT_MEETING_HOTKEY = 'Control+Shift+M';

	const POLL_MS = 1000;
	const RESTART_HINT_POLLS = 3;
	const WIZARD_DISMISSED_KEY = 'tmgr.systemVoice.wizardBannerDismissed.v1';

	const readFlag = (key: string): boolean => {
		try {
			return globalThis.localStorage?.getItem(key) === '1';
		} catch {
			return false;
		}
	};

	type FlagKey =
		| 'enabled'
		| 'actionEnabled'
		| 'switchCommandEnabled'
		| 'sendCommandEnabled'
		| 'cues'
		| 'pauseMediaDuringDictation'
		| 'pinTargetWindow'
		| 'followKeyboardLayoutLang'
		| 'liveStreamingPreview';

	export default defineComponent({
		name: 'SystemVoiceCard',
		components: { SystemVoiceWizard },
		data() {
			return {
				systemVoice,
				status: null as SystemVoiceStatus | null,
				devices: [] as string[],
				saveError: null as string | null,
				hotkeyProblem: null as 'needs-modifier' | 'reserved' | null,
				actionHotkeyProblem: null as
					'needs-modifier' | 'reserved' | 'collision' | null,
				meetingHotkeyEnabled: true,
				meetingHotkey: DEFAULT_MEETING_HOTKEY,
				meetingHotkeyError: null as string | null,
				meetingHotkeyProblem: null as
					'needs-modifier' | 'reserved' | 'collision' | null,
				accessibilityPolls: null as number | null,
				pollTimer: null as ReturnType<typeof setInterval> | null,
				unlisten: null as (() => void) | null,
				wizardOpen: false,
				wizardCompleted: readFlag(SYSTEM_VOICE_WIZARD_COMPLETED_KEY),
				wizardBannerDismissed: readFlag(WIZARD_DISMISSED_KEY),
			};
		},
		computed: {
			visible(): boolean {
				return this.status?.supported === true;
			},
			micGranted(): boolean {
				return this.status?.mic === 'granted';
			},
			accessibilityGranted(): boolean {
				return this.status?.accessibility === true;
			},
			canEnable(): boolean {
				return canEnableSystemVoice(this.status);
			},
			hasInstalledModel(): boolean {
				return sttModels.items.some((m) => m.installed);
			},
			showWizardBanner(): boolean {
				if (
					this.wizardOpen ||
					this.wizardCompleted ||
					this.wizardBannerDismissed
				) {
					return false;
				}
				return (
					!this.systemVoice.settings.enabled ||
					!this.canEnable ||
					!this.hasInstalledModel
				);
			},
			showRestartHint(): boolean {
				return (
					this.accessibilityPolls !== null &&
					this.accessibilityPolls >= RESTART_HINT_POLLS &&
					!this.accessibilityGranted
				);
			},
			deviceOptions(): string[] {
				const saved = this.systemVoice.settings.inputDeviceName;
				const list = [...this.devices];
				if (saved && !list.includes(saved)) list.push(saved);
				return list;
			},
		},
		async mounted() {
			if (!isDesktopApp()) return;
			await this.refresh();
			void this.refreshMeetingHotkey();
			this.devices = await listSystemVoiceInputDevices().catch(() => []);
			this.unlisten = await subscribeSystemVoiceState((next) => {
				this.status = next;
			}).catch(() => null);
			this.pollTimer = setInterval(() => void this.refresh(), POLL_MS);
		},
		beforeUnmount() {
			if (this.pollTimer) clearInterval(this.pollTimer);
			this.unlisten?.();
		},
		methods: {
			async refresh(): Promise<void> {
				try {
					this.status = await fetchSystemVoiceStatus();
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
				await this.refresh();
			},
			async save(patch: Partial<SystemVoiceSettings>): Promise<void> {
				systemVoice.update(patch);
				this.saveError = null;
				try {
					this.status = await pushSystemVoiceSettings();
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
			onActionHotkeyKey(event: KeyboardEvent): void {
				const accelerator = eventToAccelerator(event);
				if (!accelerator) return;
				event.preventDefault();
				const problem = validateAccelerator(accelerator);
				if (problem) {
					this.actionHotkeyProblem = problem;
					return;
				}
				if (
					accelerator.toLowerCase() ===
					this.systemVoice.settings.hotkey.trim().toLowerCase()
				) {
					this.actionHotkeyProblem = 'collision';
					return;
				}
				this.actionHotkeyProblem = null;
				void this.save({ actionHotkey: accelerator });
			},
			async refreshMeetingHotkey(): Promise<void> {
				try {
					const st = await invoke<RecorderHotkeyStatus>('recorder_hotkey_get');
					this.meetingHotkeyEnabled = st.enabled;
					if (st.hotkey) this.meetingHotkey = st.hotkey;
					this.meetingHotkeyError = st.error ?? null;
				} catch {
					return;
				}
			},
			async saveMeetingHotkey(enabled: boolean, hotkey: string): Promise<void> {
				this.meetingHotkeyError = null;
				try {
					const st = await invoke<RecorderHotkeyStatus>('recorder_hotkey_set', {
						enabled,
						hotkey,
					});
					this.meetingHotkeyEnabled = st.enabled;
					this.meetingHotkey = st.hotkey || hotkey;
					this.meetingHotkeyError = st.error ?? null;
				} catch (e) {
					this.meetingHotkeyError = String(e);
				}
			},
			onMeetingHotkeyToggle(event: Event): void {
				const checked = (event.target as HTMLInputElement).checked;
				this.meetingHotkeyEnabled = checked;
				this.meetingHotkeyProblem = null;
				void this.saveMeetingHotkey(checked, this.meetingHotkey);
			},
			onMeetingHotkeyKey(event: KeyboardEvent): void {
				const accelerator = eventToAccelerator(event);
				if (!accelerator) return;
				event.preventDefault();
				const problem = validateAccelerator(accelerator);
				if (problem) {
					this.meetingHotkeyProblem = problem;
					return;
				}
				const norm = accelerator.toLowerCase();
				const dictation = this.systemVoice.settings.hotkey.trim().toLowerCase();
				const inbox = this.systemVoice.settings.actionHotkey
					.trim()
					.toLowerCase();
				if (norm === dictation || norm === inbox) {
					this.meetingHotkeyProblem = 'collision';
					return;
				}
				this.meetingHotkeyProblem = null;
				this.meetingHotkey = accelerator;
				void this.saveMeetingHotkey(this.meetingHotkeyEnabled, accelerator);
			},
			onActionDefaultPage(event: Event): void {
				const value = (event.target as HTMLInputElement).value.trim();
				void this.save({
					actionDefaultPage: value || 'Quick Notes',
				});
			},
			onTriggerMode(mode: TriggerMode): void {
				if (this.systemVoice.settings.triggerMode === mode) return;
				void this.save({ triggerMode: mode });
			},
			onAliases(event: Event): void {
				void this.save({
					aliases: (event.target as HTMLTextAreaElement).value,
				});
			},
			onBlockedApps(event: Event): void {
				void this.save({
					blockedApps: (event.target as HTMLTextAreaElement).value.split(
						/\r?\n/,
					),
				});
			},
			onDevice(event: Event): void {
				void this.save({
					inputDeviceName: (event.target as HTMLSelectElement).value,
				});
			},
			dismissWizardBanner(): void {
				this.wizardBannerDismissed = true;
				try {
					globalThis.localStorage?.setItem(WIZARD_DISMISSED_KEY, '1');
				} catch {
					// storage unavailable
				}
			},
			onWizardComplete(): void {
				this.wizardCompleted = true;
			},
			async retryLast(): Promise<void> {
				this.saveError = null;
				try {
					this.status = await retryLastSystemVoice();
				} catch (e) {
					this.saveError = String(e);
				}
			},
		},
	});
</script>

<style scoped>
	.svc {
		margin-top: 12px;
	}
	.svc-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.svc-head h5 {
		margin: 0;
	}
	.svc-wizard-banner {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin: 8px 0 10px;
		padding: 8px 12px;
		border-radius: 8px;
		border: 1px solid
			color-mix(in srgb, var(--accent, #3b82f6) 40%, transparent);
		background: color-mix(in srgb, var(--accent, #3b82f6) 12%, transparent);
	}
	.svc-wizard-banner-cta {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent, #3b82f6);
		font-weight: 600;
		font-size: 12px;
		cursor: pointer;
		text-align: left;
		flex: 1;
	}
	.svc-wizard-banner-dismiss {
		background: none;
		border: 0;
		color: inherit;
		font-size: 16px;
		line-height: 1;
		cursor: pointer;
		opacity: 0.7;
		padding: 0 4px;
	}
	.svc-wizard-banner-dismiss:hover {
		opacity: 1;
	}
	.svc-label {
		font-weight: 600;
		margin: 8px 0 4px;
	}
	.svc-action-section {
		margin: 12px 0;
		padding: 10px 12px;
		border-radius: 8px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
		background: var(--bg-soft, rgba(255, 255, 255, 0.03));
	}
	.svc-action-section .svc-label {
		margin-top: 0;
	}
	.svc-default-page-row input {
		flex: 1;
		min-width: 140px;
	}
	.svc-check {
		margin-left: auto;
		opacity: 0.8;
	}
	.svc-aliases-row,
	.svc-blocked-row {
		align-items: flex-start;
		flex-direction: column;
	}
	.svc-aliases,
	.svc-blocked {
		width: 100%;
		font-family: var(--mono, ui-monospace, monospace);
	}
	.svc-trigger-row {
		justify-content: space-between;
	}
	.svc-segmented {
		display: inline-flex;
		border-radius: 7px;
		border: 1px solid var(--border, rgba(255, 255, 255, 0.14));
		overflow: hidden;
		background: var(--bg-soft, rgba(255, 255, 255, 0.04));
	}
	.svc-seg-btn {
		border: 0;
		background: transparent;
		color: inherit;
		font-size: 12px;
		padding: 4px 10px;
		cursor: pointer;
		opacity: 0.78;
	}
	.svc-seg-btn.active {
		background: var(--accent, #3b82f6);
		color: #fff;
		opacity: 1;
		font-weight: 600;
	}
	.svc-retry-last {
		margin-left: 6px;
	}
</style>
