<template>
	<div v-if="visible" class="svc">
		<h5>{{ $t('manager.systemVoice.title') }}</h5>
		<p class="hint">{{ $t('manager.systemVoice.intro') }}</p>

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
		subscribeSystemVoiceState,
		systemVoice,
		type SystemVoicePermission,
		type SystemVoiceSettings,
		type SystemVoiceStatus,
	} from '../stt/systemVoice';

	const POLL_MS = 1000;
	const RESTART_HINT_POLLS = 3;

	type FlagKey =
		| 'enabled'
		| 'switchCommandEnabled'
		| 'sendCommandEnabled'
		| 'cues'
		| 'pauseMediaDuringDictation';

	export default defineComponent({
		name: 'SystemVoiceCard',
		data() {
			return {
				systemVoice,
				status: null as SystemVoiceStatus | null,
				devices: [] as string[],
				saveError: null as string | null,
				hotkeyProblem: null as 'needs-modifier' | 'reserved' | null,
				accessibilityPolls: null as number | null,
				pollTimer: null as ReturnType<typeof setInterval> | null,
				unlisten: null as (() => void) | null,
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
		},
	});
</script>

<style scoped>
	.svc {
		margin-top: 12px;
	}
	.svc-label {
		font-weight: 600;
		margin: 8px 0 4px;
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
</style>
